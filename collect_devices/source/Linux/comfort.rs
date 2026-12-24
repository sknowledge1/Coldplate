use std::fs;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use coldplate_device::hidraw::Hidraw;
use coldplate_i18n::tr;

use crate::record::{Fault, Link};
use crate::trial::safety::Heat;

const AGAIN: Duration = Duration::from_secs(2);

struct Asked {
    at: Instant,
    heat: Heat,
}

pub(crate) struct Thermometer {
    processors: Vec<PathBuf>,
    graphics: Vec<PathBuf>,
    nvidia: Arc<AtomicI32>,
    stop: Arc<AtomicBool>,
    last: Mutex<Option<Asked>>,
}

impl Thermometer {
    pub fn new() -> Self {
        let mut found = Self {
            processors: Vec::new(),
            graphics: Vec::new(),
            nvidia: Arc::default(),
            stop: Arc::default(),
            last: Mutex::new(None),
        };
        for chip in fs::read_dir("/sys/class/hwmon")
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = chip.path();
            let name = fs::read_to_string(path.join("name")).unwrap_or_default();
            let first = path.join("temp1_input");
            match name.trim() {
                "k10temp" | "coretemp" | "zenpower" => found.processors.push(first),
                "amdgpu" | "nouveau" | "xe" | "i915" | "radeon" => found.graphics.push(first),
                _ => {}
            }
        }
        if fs::exists("/proc/driver/nvidia/version").unwrap_or(false) {
            let (value, stop) = (found.nvidia.clone(), found.stop.clone());
            _ = std::thread::Builder::new().spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let read = Command::new("nvidia-smi")
                        .args([
                            "--query-gpu=temperature.gpu",
                            "--format=csv,noheader,nounits",
                        ])
                        .stderr(Stdio::null())
                        .output();
                    let highest = read.ok().and_then(|out| {
                        let text = String::from_utf8_lossy(&out.stdout).into_owned();
                        text.lines().filter_map(|l| l.trim().parse().ok()).max()
                    });
                    value.store(highest.unwrap_or(0), Ordering::Relaxed);
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
        }
        found
    }

    pub fn read(&self) -> Heat {
        let Ok(mut last) = self.last.lock() else {
            return Heat::default();
        };
        if let Some(asked) = last.as_ref().filter(|asked| asked.at.elapsed() < AGAIN) {
            return asked.heat;
        }
        let highest = |files: &[PathBuf]| {
            files
                .iter()
                .filter_map(|f| fs::read_to_string(f).ok()?.trim().parse::<i32>().ok())
                .max()
                .map(|milli| milli / 1_000)
        };
        let nvidia = Some(self.nvidia.load(Ordering::Relaxed)).filter(|&t| t > 0);
        let heat = Heat {
            processor: highest(&self.processors),
            graphics: highest(&self.graphics).max(nvidia),
        };
        *last = Some(Asked {
            at: Instant::now(),
            heat,
        });
        heat
    }
}

impl Drop for Thermometer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct Awake(Child);

impl Awake {
    pub fn keep(folder: &std::path::Path) -> Result<Self, String> {
        let refused = || {
            tr(
                "This program cannot keep the computer awake. Turn off automatic sleep before you go on.",
            )
        };
        let mut child = Command::new("systemd-inhibit")
            .args([
                "--what=sleep:idle:handle-lid-switch",
                "--who=Coldplate Device Collector",
                "--why=Tests on cooling devices",
                "--mode=block",
                "sh",
                "-c",
                "echo ready; exec cat",
            ])
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|_| refused())?;
        let mut ready = [0; 5];
        let blocked = child
            .stdout
            .as_mut()
            .is_some_and(|out| out.read_exact(&mut ready).is_ok());
        let awake = Self(child);
        if blocked { Ok(awake) } else { Err(refused()) }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        _ = self.0.wait();
    }
}

pub(crate) struct Onlooker(Hidraw);

impl Onlooker {
    pub fn new(node: PathBuf) -> Result<Self, String> {
        Hidraw::open_read_only_nonblocking(node)
            .map(Self)
            .map_err(|e| e.to_string())
    }
}

impl Link for Onlooker {
    fn feature(&mut self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
        self.0.get_feature_report(id, len).map_err(|e| {
            if e.raw_os_error() == Some(libc::ENODEV) {
                Fault::Gone
            } else {
                Fault::NoAnswer
            }
        })
    }

    fn set_feature(&mut self, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::Refused)
    }

    fn output(&mut self, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::Refused)
    }

    fn bulk(&mut self, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::Refused)
    }

    fn input(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, Fault> {
        self.0.read_input_report(wait).map_err(|_| Fault::Gone)
    }
}
