use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::trf;
use coldplate_ipc::{AUDIO_BANDS, Audio, AudioFilter};
use libloading::Library;

use crate::threads;

pub const RATE: u32 = 44_100;
const WINDOW: usize = 4096;
const HOP: usize = 1411;
const SPECTRUM_FLOOR: f64 = -80.0;
const CHANNEL_FLOOR: f64 = -60.0;
const HANN_SPREAD: f64 = 1.5;
const CHECK_EVERY: Duration = Duration::from_secs(2);
const LEVEL_AGE: Duration = Duration::from_secs(3);
const DEVICE_RANGE: f64 = 45.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub left: f64,
    pub right: f64,
    pub both: f64,
    pub bands: [f64; 24],
}

fn band_edges() -> [(f64, f64); 24] {
    let mut edges = [(0.0, 0.0); 24];
    for (index, edge) in edges.iter_mut().enumerate() {
        let centre = AUDIO_BANDS[index];
        let below = if index == 0 {
            centre * centre / AUDIO_BANDS[1]
        } else {
            AUDIO_BANDS[index - 1]
        };
        let above = if index == 23 {
            centre * centre / AUDIO_BANDS[22]
        } else {
            AUDIO_BANDS[index + 1]
        };
        *edge = ((below * centre).sqrt(), (centre * above).sqrt());
    }
    edges
}

pub struct Analyzer {
    mono: Vec<f32>,
    next: usize,
    fresh: usize,
    peaks: (f32, f32, f32),
    shape: Vec<f32>,
    bins: Vec<(usize, usize)>,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new(RATE)
    }
}

impl Analyzer {
    pub fn new(rate: u32) -> Self {
        let shape = (0..WINDOW)
            .map(|n| {
                let phase = std::f32::consts::TAU * n as f32 / WINDOW as f32;
                0.5 - 0.5 * phase.cos()
            })
            .collect();
        let width = f64::from(rate) / WINDOW as f64;
        let bins = band_edges()
            .iter()
            .map(|(low, high)| {
                let first = (low / width).ceil().max(1.0) as usize;
                let last = ((high / width).ceil() as usize).max(first + 1);
                (first, last.min(WINDOW / 2))
            })
            .collect();
        Self {
            mono: vec![0.0; WINDOW],
            next: 0,
            fresh: 0,
            peaks: (0.0, 0.0, 0.0),
            shape,
            bins,
        }
    }

    pub fn feed(&mut self, samples: &[f32]) -> Vec<Frame> {
        let mut frames = Vec::new();
        for pair in samples.as_chunks::<2>().0 {
            let (left, right) = (pair[0], pair[1]);
            let mono = (left + right) / 2.0;
            self.peaks.0 = self.peaks.0.max(left.abs());
            self.peaks.1 = self.peaks.1.max(right.abs());
            self.peaks.2 = self.peaks.2.max(mono.abs());
            self.mono[self.next] = mono;
            self.next = (self.next + 1) % WINDOW;
            self.fresh += 1;
            if self.fresh >= HOP {
                self.fresh = 0;
                frames.push(self.analyse());
            }
        }
        frames
    }

    fn analyse(&mut self) -> Frame {
        let mut re: Vec<f32> = self
            .shape
            .iter()
            .enumerate()
            .map(|(n, weight)| self.mono[(self.next + n) % WINDOW] * weight)
            .collect();
        let mut im = vec![0.0; WINDOW];
        fft(&mut re, &mut im);
        let full = (WINDOW / 4) as f64;
        let mut bands = [0.0; 24];
        for (band, &(first, last)) in bands.iter_mut().zip(&self.bins) {
            let power: f64 = (first..last)
                .map(|bin| f64::from(re[bin] * re[bin] + im[bin] * im[bin]))
                .sum();
            *band = decibels((power / HANN_SPREAD).sqrt() / full);
        }
        let (left, right, both) = std::mem::take(&mut self.peaks);
        Frame {
            left: f64::from(left),
            right: f64::from(right),
            both: f64::from(both),
            bands,
        }
    }
}

fn decibels(share: f64) -> f64 {
    if share <= 1e-6 {
        -120.0
    } else {
        20.0 * share.log10()
    }
}

fn fill(decibels: f64, floor: f64) -> f64 {
    ((decibels - floor) / -floor).clamp(0.0, 1.0) * 100.0
}

pub fn volume_byte(peak: f64) -> u8 {
    if peak <= 0.0 {
        return 0;
    }
    (255.0 * (1.0 + 20.0 * peak.log10() / DEVICE_RANGE))
        .floor()
        .clamp(0.0, 255.0) as u8
}

pub fn filter_byte(percent: f64) -> u8 {
    (percent * 2.55).round().clamp(0.0, 255.0) as u8
}

pub fn filter_level(filter: &AudioFilter, bands: &[f64; 24]) -> f64 {
    let top = bands.len() - 1;
    let first = usize::from(filter.first_band).min(top);
    let last = usize::from(filter.last_band).clamp(first, top);
    let loudest = bands[first..=last]
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let floor = -(20.0 + 0.8 * filter.sensitivity.clamp(0.0, 100.0));
    fill(loudest, floor)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Left,
    Right,
    Band(u8),
    Filter(u32),
}

impl Part {
    pub fn id(self) -> String {
        match self {
            Self::Left => "audio/left".to_string(),
            Self::Right => "audio/right".to_string(),
            Self::Band(band) => format!("audio/band{band}"),
            Self::Filter(id) => format!("audio/filter{id}"),
        }
    }
}

#[derive(Debug, Default)]
pub struct Levels {
    parts: Mutex<HashMap<Part, (f64, u32, f64, Instant)>>,
}

impl Levels {
    pub fn add(&self, frame: &Frame, filters: &[AudioFilter]) {
        let mut parts = self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        let heard = Instant::now();
        let mut put = |part, value: f64| {
            let entry = parts.entry(part).or_insert((0.0, 0, 0.0, heard));
            entry.0 += value;
            entry.1 += 1;
            entry.3 = heard;
        };
        put(Part::Left, fill(decibels(frame.left), CHANNEL_FLOOR));
        put(Part::Right, fill(decibels(frame.right), CHANNEL_FLOOR));
        for (band, decibels) in frame.bands.iter().enumerate() {
            put(Part::Band(band as u8), fill(*decibels, SPECTRUM_FLOOR));
        }
        for filter in filters {
            put(Part::Filter(filter.id), filter_level(filter, &frame.bands));
        }
    }

    pub fn read(&self, part: Part) -> Option<f64> {
        let mut parts = self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = parts.get_mut(&part)?;
        if entry.3.elapsed() > LEVEL_AGE {
            return None;
        }
        if entry.1 > 0 {
            entry.2 = entry.0 / f64::from(entry.1);
            entry.0 = 0.0;
            entry.1 = 0;
        }
        Some(entry.2)
    }
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut length = 2;
    while length <= n {
        let angle = -std::f64::consts::TAU / length as f64;
        let (step_re, step_im) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(length) {
            let (mut w_re, mut w_im) = (1.0f64, 0.0f64);
            for k in 0..length / 2 {
                let (a, b) = (start + k, start + k + length / 2);
                let t_re = (w_re as f32) * re[b] - (w_im as f32) * im[b];
                let t_im = (w_re as f32) * im[b] + (w_im as f32) * re[b];
                re[b] = re[a] - t_re;
                im[b] = im[a] - t_im;
                re[a] += t_re;
                im[a] += t_im;
                (w_re, w_im) = (
                    w_re * step_re - w_im * step_im,
                    w_re * step_im + w_im * step_re,
                );
            }
        }
        length <<= 1;
    }
}

#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

const S16LE: c_int = 3;
const RECORD: c_int = 2;

type New = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    c_int,
    *const c_char,
    *const c_char,
    *const SampleSpec,
    *const c_void,
    *const BufferAttr,
    *mut c_int,
) -> *mut c_void;
type Read = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);

struct Stream {
    handle: *mut c_void,
    read: Read,
    free: Free,
    _library: Library,
}

impl Stream {
    fn open(source: &str) -> Result<Self, String> {
        // SAFETY: loading the sound server's client library runs its
        // initialisers, which have no requirements of their own.
        let library = unsafe { Library::new("libpulse-simple.so.0") }
            .map_err(|error| format!("libpulse-simple: {error}"))?;
        // SAFETY: the types are those of the library's C declarations.
        let (new, read, free) = unsafe {
            (
                *library
                    .get::<New>(b"pa_simple_new\0")
                    .map_err(|e| e.to_string())?,
                *library
                    .get::<Read>(b"pa_simple_read\0")
                    .map_err(|e| e.to_string())?,
                *library
                    .get::<Free>(b"pa_simple_free\0")
                    .map_err(|e| e.to_string())?,
            )
        };
        let name = c"Coldplate";
        let stream = c"Audio analysis";
        let source =
            CString::new(source).map_err(|_| "a device name with a zero byte".to_string())?;
        let spec = SampleSpec {
            format: S16LE,
            rate: RATE,
            channels: 2,
        };
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: 4096,
        };
        let mut error: c_int = 0;
        // SAFETY: every pointer is valid for the call, and the server name
        // may be null for the default one.
        let handle = unsafe {
            new(
                std::ptr::null(),
                name.as_ptr(),
                RECORD,
                source.as_ptr(),
                stream.as_ptr(),
                &raw const spec,
                std::ptr::null(),
                &raw const attr,
                &raw mut error,
            )
        };
        if handle.is_null() {
            return Err(format!(
                "the sound server did not open a stream (error {error})"
            ));
        }
        Ok(Self {
            handle,
            read,
            free,
            _library: library,
        })
    }

    fn read(&mut self, samples: &mut [i16]) -> Result<(), String> {
        let mut error: c_int = 0;
        // SAFETY: the buffer is valid for its length in bytes, and the
        // handle is open until `drop`.
        let result = unsafe {
            (self.read)(
                self.handle,
                samples.as_mut_ptr().cast(),
                std::mem::size_of_val(samples),
                &raw mut error,
            )
        };
        if result < 0 {
            return Err(format!(
                "reading from the sound server failed (error {error})"
            ));
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `pa_simple_new` and is freed once.
        unsafe { (self.free)(self.handle) };
    }
}

type Heard = Arc<Mutex<Option<(Frame, Instant)>>>;

pub struct Capture {
    stop: Arc<AtomicBool>,
    pub levels: Arc<Levels>,
    heard: Heard,
    pub problem: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn start(audio: &Audio) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let levels = Arc::new(Levels::default());
        let heard: Heard = Arc::default();
        let problem = Arc::new(Mutex::new(None));
        let thread = {
            let (stop, levels, heard, problem) = (
                Arc::clone(&stop),
                Arc::clone(&levels),
                Arc::clone(&heard),
                Arc::clone(&problem),
            );
            let (device, filters) = (audio.device.clone(), audio.filters.clone());
            threads::spawn("coldplate-audio", move || {
                listen(&device, &filters, &stop, (&levels, &heard), &problem);
            })
        };
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                *problem.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(threads::problem(&error));
                None
            }
        };
        Self {
            stop,
            levels,
            heard,
            problem,
            thread,
        }
    }

    pub fn heard(&self) -> Option<(Frame, Instant)> {
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn rest(stop: &AtomicBool) -> bool {
    for _ in 0..50 {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    stop.load(Ordering::Relaxed)
}

fn listen(
    device: &str,
    filters: &[AudioFilter],
    stop: &AtomicBool,
    (levels, heard): (&Levels, &Mutex<Option<(Frame, Instant)>>),
    problem: &Mutex<Option<String>>,
) {
    let say = |what: String| *problem.lock().unwrap_or_else(PoisonError::into_inner) = Some(what);
    let mut analyzer = Analyzer::default();
    let mut samples = vec![0i16; 2048];
    let mut scaled = vec![0f32; samples.len()];
    let mut server: Option<Introspect> = None;
    while !stop.load(Ordering::Relaxed) {
        if !server.as_mut().is_some_and(Introspect::ready) {
            server = Introspect::connect().ok();
        }
        let target = match choose(
            device,
            server.as_mut().map(|server| server as &mut dyn Server),
        ) {
            Ok(target) => target,
            Err(error) => {
                say(error);
                if rest(stop) {
                    return;
                }
                continue;
            }
        };
        let mut stream = match Stream::open(&target.source()) {
            Ok(stream) => stream,
            Err(error) => {
                say(error);
                if rest(stop) {
                    return;
                }
                continue;
            }
        };
        let mut checked = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            if let Err(error) = stream.read(&mut samples) {
                say(error);
                break;
            }
            for (to, from) in scaled.iter_mut().zip(&samples) {
                *to = f32::from(*from) / 32_768.0;
            }
            for frame in analyzer.feed(&scaled) {
                levels.add(&frame, filters);
                *heard.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some((frame, Instant::now()));
            }
            if checked.elapsed() >= CHECK_EVERY {
                checked = Instant::now();
                if let Some(server) = server.as_mut()
                    && !still_right(&target, server)
                {
                    break;
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Default { sink: Option<String> },
    Named(String),
}

impl Target {
    fn source(&self) -> String {
        match self {
            Self::Default { sink: Some(sink) } => format!("{sink}.monitor"),
            Self::Default { sink: None } => "@DEFAULT_MONITOR@".to_string(),
            Self::Named(name) => name.clone(),
        }
    }
}

trait Server {
    fn default_sink(&mut self) -> Result<String, String>;
    fn has_source(&mut self, name: &str) -> Result<bool, String>;
}

fn choose(device: &str, server: Option<&mut dyn Server>) -> Result<Target, String> {
    let device = device.trim();
    if device.is_empty() {
        let sink = server
            .and_then(|server| server.default_sink().ok())
            .filter(|sink| !sink.is_empty());
        return Ok(Target::Default { sink });
    }
    match server.map(|server| server.has_source(device)) {
        // i18n: why the audio analysis cannot listen; {0} is the name of a source typed on the Audio and Video page
        Some(Ok(false)) => Err(trf(
            "the sound server has no source named \u{201c}{0}\u{201d}",
            &[&device],
        )),
        _ => Ok(Target::Named(device.to_string())),
    }
}

fn still_right(target: &Target, server: &mut dyn Server) -> bool {
    match target {
        Target::Default { sink: Some(sink) } => match server.default_sink() {
            Ok(now) => now.is_empty() || now == *sink,
            Err(_) => true,
        },
        Target::Default { sink: None } => true,
        Target::Named(name) => server.has_source(name).unwrap_or(true),
    }
}

#[repr(C)]
struct ServerInfo {
    user_name: *const c_char,
    host_name: *const c_char,
    server_version: *const c_char,
    server_name: *const c_char,
    sample_spec: SampleSpec,
    default_sink_name: *const c_char,
}

type Pointer = *mut c_void;
type ServerInfoCallback = unsafe extern "C" fn(Pointer, *const ServerInfo, Pointer);
type SourceInfoCallback = unsafe extern "C" fn(Pointer, *const c_void, c_int, Pointer);

const NO_AUTOSPAWN: c_int = 1;
const READY: c_int = 4;
const FAILED: c_int = 5;
const TERMINATED: c_int = 6;
const RUNNING: c_int = 0;
const NO_ENTITY: c_int = 5;
const ASK_TIMEOUT: Duration = Duration::from_secs(1);

struct Functions {
    mainloop_iterate: unsafe extern "C" fn(Pointer, c_int, *mut c_int) -> c_int,
    mainloop_free: unsafe extern "C" fn(Pointer),
    context_get_state: unsafe extern "C" fn(Pointer) -> c_int,
    context_errno: unsafe extern "C" fn(Pointer) -> c_int,
    context_disconnect: unsafe extern "C" fn(Pointer),
    context_unref: unsafe extern "C" fn(Pointer),
    get_server_info: unsafe extern "C" fn(Pointer, ServerInfoCallback, Pointer) -> Pointer,
    get_source_info_by_name:
        unsafe extern "C" fn(Pointer, *const c_char, SourceInfoCallback, Pointer) -> Pointer,
    operation_get_state: unsafe extern "C" fn(Pointer) -> c_int,
    operation_cancel: unsafe extern "C" fn(Pointer),
    operation_unref: unsafe extern "C" fn(Pointer),
}

struct Introspect {
    functions: Functions,
    mainloop: Pointer,
    context: Pointer,
    _library: Library,
}

#[derive(Default)]
struct Answer {
    sink: Option<String>,
    found: Option<Result<bool, String>>,
    errno: Option<unsafe extern "C" fn(Pointer) -> c_int>,
}

unsafe extern "C" fn server_info(_context: Pointer, info: *const ServerInfo, answer: Pointer) {
    // SAFETY: `answer` is the `Answer` handed over with the request, alive
    // until the request is done or cancelled; `info` is valid during the
    // call, and its name a C string when it is not null.
    unsafe {
        let answer = &mut *answer.cast::<Answer>();
        let name = info.as_ref().map(|info| info.default_sink_name);
        answer.sink = Some(match name {
            Some(name) if !name.is_null() => CStr::from_ptr(name).to_string_lossy().into_owned(),
            _ => String::new(),
        });
    }
}

unsafe extern "C" fn source_info(
    context: Pointer,
    info: *const c_void,
    end: c_int,
    answer: Pointer,
) {
    // SAFETY: as in `server_info`; the errno function is that of the
    // library that is loaded while the request runs.
    unsafe {
        let answer = &mut *answer.cast::<Answer>();
        if !info.is_null() {
            answer.found = Some(Ok(true));
        } else if end < 0 {
            let error = answer.errno.map_or(0, |errno| errno(context));
            answer.found = Some(if error == NO_ENTITY {
                Ok(false)
            } else {
                Err(format!("the sound server did not say (error {error})"))
            });
        } else if answer.found.is_none() {
            answer.found = Some(Ok(false));
        }
    }
}

impl Introspect {
    fn connect() -> Result<Self, String> {
        // SAFETY: loading the sound server's client library runs its
        // initialisers; the types are those of its C declarations, and
        // every pointer passed is valid for the call.
        unsafe {
            let library =
                Library::new("libpulse.so.0").map_err(|error| format!("libpulse: {error}"))?;
            macro_rules! function {
                ($name:literal) => {
                    *library
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|error| error.to_string())?
                };
            }
            let mainloop_new: unsafe extern "C" fn() -> Pointer = function!("pa_mainloop_new");
            let mainloop_get_api: unsafe extern "C" fn(Pointer) -> Pointer =
                function!("pa_mainloop_get_api");
            let context_new: unsafe extern "C" fn(Pointer, *const c_char) -> Pointer =
                function!("pa_context_new");
            let context_connect: unsafe extern "C" fn(
                Pointer,
                *const c_char,
                c_int,
                *const c_void,
            ) -> c_int = function!("pa_context_connect");
            let functions = Functions {
                mainloop_iterate: function!("pa_mainloop_iterate"),
                mainloop_free: function!("pa_mainloop_free"),
                context_get_state: function!("pa_context_get_state"),
                context_errno: function!("pa_context_errno"),
                context_disconnect: function!("pa_context_disconnect"),
                context_unref: function!("pa_context_unref"),
                get_server_info: function!("pa_context_get_server_info"),
                get_source_info_by_name: function!("pa_context_get_source_info_by_name"),
                operation_get_state: function!("pa_operation_get_state"),
                operation_cancel: function!("pa_operation_cancel"),
                operation_unref: function!("pa_operation_unref"),
            };
            let mainloop = mainloop_new();
            if mainloop.is_null() {
                return Err("the sound server's main loop did not start".to_string());
            }
            let name = c"Coldplate";
            let context = context_new(mainloop_get_api(mainloop), name.as_ptr());
            if context.is_null() {
                (functions.mainloop_free)(mainloop);
                return Err("no context for the sound server".to_string());
            }
            let mut introspect = Self {
                functions,
                mainloop,
                context,
                _library: library,
            };
            if context_connect(context, std::ptr::null(), NO_AUTOSPAWN, std::ptr::null()) < 0 {
                return Err("the sound server cannot be reached".to_string());
            }
            let began = Instant::now();
            loop {
                match (introspect.functions.context_get_state)(context) {
                    READY => return Ok(introspect),
                    FAILED | TERMINATED => {
                        return Err("the sound server cannot be reached".to_string());
                    }
                    _ if began.elapsed() > ASK_TIMEOUT => {
                        return Err("the sound server did not answer".to_string());
                    }
                    _ => introspect.turn(),
                }
            }
        }
    }

    fn ready(&mut self) -> bool {
        // SAFETY: the context is this value's and alive until `drop`.
        unsafe { (self.functions.context_get_state)(self.context) == READY }
    }

    fn turn(&mut self) {
        // SAFETY: the main loop is this value's and alive until `drop`.
        let dispatched =
            unsafe { (self.functions.mainloop_iterate)(self.mainloop, 0, std::ptr::null_mut()) };
        if dispatched <= 0 {
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn finish(&mut self, operation: Pointer) -> Result<(), String> {
        if operation.is_null() {
            return Err("the sound server took no request".to_string());
        }
        let began = Instant::now();
        // SAFETY: the operation was returned by this context and is let
        // go once, here.
        unsafe {
            while (self.functions.operation_get_state)(operation) == RUNNING {
                if began.elapsed() > ASK_TIMEOUT || !self.ready() {
                    (self.functions.operation_cancel)(operation);
                    (self.functions.operation_unref)(operation);
                    return Err("the sound server did not answer".to_string());
                }
                self.turn();
            }
            (self.functions.operation_unref)(operation);
        }
        Ok(())
    }
}

impl Server for Introspect {
    fn default_sink(&mut self) -> Result<String, String> {
        let mut answer = Answer::default();
        // SAFETY: `answer` outlives the request: `finish` waits for it or
        // cancels it.
        let operation = unsafe {
            (self.functions.get_server_info)(self.context, server_info, (&raw mut answer).cast())
        };
        self.finish(operation)?;
        answer
            .sink
            .ok_or_else(|| "the sound server did not say".to_string())
    }

    fn has_source(&mut self, name: &str) -> Result<bool, String> {
        let name = CString::new(name).map_err(|_| "a device name with a zero byte".to_string())?;
        let mut answer = Answer {
            errno: Some(self.functions.context_errno),
            ..Answer::default()
        };
        // SAFETY: as in `default_sink`; the name lives until it returns.
        let operation = unsafe {
            (self.functions.get_source_info_by_name)(
                self.context,
                name.as_ptr(),
                source_info,
                (&raw mut answer).cast(),
            )
        };
        self.finish(operation)?;
        answer
            .found
            .unwrap_or_else(|| Err("the sound server did not say".to_string()))
    }
}

impl Drop for Introspect {
    fn drop(&mut self) {
        // SAFETY: the context and the main loop are this value's and let go
        // once, the context first.
        unsafe {
            (self.functions.context_disconnect)(self.context);
            (self.functions.context_unref)(self.context);
            (self.functions.mainloop_free)(self.mainloop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_bytes_match_those_the_windows_software_sent_for_measured_tones() {
        for (decibels, byte) in [
            (-5.2034, 225),
            (-6.4528, 218),
            (-11.224, 191),
            (-12.474, 184),
        ] {
            assert_eq!(volume_byte(10f64.powf(decibels / 20.0)), byte);
        }
        assert_eq!(volume_byte(0.0), 0);
        assert_eq!(volume_byte(1.0), 255);
    }
}
