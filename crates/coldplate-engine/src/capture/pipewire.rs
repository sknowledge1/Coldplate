use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::fd::{IntoRawFd as _, OwnedFd};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};
use libloading::Library;

use super::{Layout, Picture};

#[cfg(test)]
mod tests;

type Pointer = *mut c_void;

const LIBRARY: &str = "libpipewire-0.3.so.0";
const INPUT: c_int = 0;
const AUTOCONNECT: c_int = 1;
const MAP_BUFFERS: c_int = 1 << 2;
const STATE_ERROR: c_int = -1;
const STATE_UNCONNECTED: c_int = 0;
const STATE_PAUSED: c_int = 2;
const STATE_STREAMING: c_int = 3;
const STALLED: Duration = Duration::from_secs(10);
const CHUNK_CORRUPTED: i32 = 1;
const ENOUGH_TO_HOLD_ONE: usize = 3;

const POD_ID: u32 = 3;
const POD_INT: u32 = 4;
const POD_RECTANGLE: u32 = 10;
const POD_FRACTION: u32 = 11;
const POD_OBJECT: u32 = 15;
const POD_CHOICE: u32 = 19;
const CHOICE_RANGE: u32 = 1;
const CHOICE_ENUM: u32 = 3;
const OBJECT_FORMAT: u32 = 0x4_0003;
const PARAM_ENUM_FORMAT: u32 = 3;
const PARAM_FORMAT: u32 = 4;
const OBJECT_BUFFERS: u32 = 0x4_0004;
const PARAM_BUFFERS: u32 = 5;
const BUFFERS_COUNT: u32 = 1;
const FORMAT_MEDIA_TYPE: u32 = 1;
const FORMAT_MEDIA_SUBTYPE: u32 = 2;
const FORMAT_VIDEO_FORMAT: u32 = 0x2_0001;
const FORMAT_VIDEO_MODIFIER: u32 = 0x2_0002;
const FORMAT_VIDEO_SIZE: u32 = 0x2_0003;
const FORMAT_VIDEO_FRAMERATE: u32 = 0x2_0004;
const MEDIA_VIDEO: u32 = 2;
const SUBTYPE_RAW: u32 = 1;

const FORMATS: [(u32, Layout); 10] = [
    (8, layout(4, 2, 1, 0)),
    (12, layout(4, 2, 1, 0)),
    (7, layout(4, 0, 1, 2)),
    (11, layout(4, 0, 1, 2)),
    (9, layout(4, 1, 2, 3)),
    (13, layout(4, 1, 2, 3)),
    (10, layout(4, 3, 2, 1)),
    (14, layout(4, 3, 2, 1)),
    (15, layout(3, 0, 1, 2)),
    (16, layout(3, 2, 1, 0)),
];

const fn layout(bytes: usize, red: usize, green: usize, blue: usize) -> Layout {
    Layout {
        bytes,
        red,
        green,
        blue,
    }
}

type Init = unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char);
type LoopNew = unsafe extern "C" fn(*const c_char, *const c_void) -> Pointer;
type LoopCall = unsafe extern "C" fn(Pointer);
type LoopStart = unsafe extern "C" fn(Pointer) -> c_int;
type LoopGet = unsafe extern "C" fn(Pointer) -> Pointer;
type ContextNew = unsafe extern "C" fn(Pointer, Pointer, usize) -> Pointer;
type ConnectFd = unsafe extern "C" fn(Pointer, c_int, Pointer, usize) -> Pointer;
type Disconnect = unsafe extern "C" fn(Pointer) -> c_int;
type PropertiesNew = unsafe extern "C" fn(*const c_char) -> Pointer;
type StreamNew = unsafe extern "C" fn(Pointer, *const c_char, Pointer) -> Pointer;
type AddListener = unsafe extern "C" fn(Pointer, *mut Hook, *const Events, Pointer);
type StreamConnect =
    unsafe extern "C" fn(Pointer, c_int, u32, c_int, *const *const c_void, u32) -> c_int;
type UpdateParams = unsafe extern "C" fn(Pointer, *const *const c_void, u32) -> c_int;
type Dequeue = unsafe extern "C" fn(Pointer) -> *mut Buffer;
type Queue = unsafe extern "C" fn(Pointer, *mut Buffer) -> c_int;

pub(super) struct Api {
    loop_new: LoopNew,
    loop_get: LoopGet,
    loop_start: LoopStart,
    loop_stop: LoopCall,
    loop_lock: LoopCall,
    loop_unlock: LoopCall,
    loop_destroy: LoopCall,
    context_new: ContextNew,
    context_destroy: LoopCall,
    connect_fd: ConnectFd,
    core_disconnect: Disconnect,
    properties_new: PropertiesNew,
    stream_new: StreamNew,
    add_listener: AddListener,
    stream_connect: StreamConnect,
    update_params: UpdateParams,
    stream_destroy: LoopCall,
    dequeue: Dequeue,
    queue: Queue,
    _library: Library,
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

impl Api {
    pub(super) fn load() -> Result<&'static Self, String> {
        API.get_or_init(|| {
            Self::open().map_err(|error| {
                // i18n: why the screen cannot be captured; {0} is what the system said went wrong
                trf("the PipeWire library cannot be loaded: {0}", &[&error])
            })
        })
        .as_ref()
        .map_err(Clone::clone)
    }

    fn open() -> Result<Self, libloading::Error> {
        // SAFETY: loading PipeWire's client library runs its initialisers,
        // which have no requirements of their own.
        let library = unsafe { Library::new(LIBRARY) }?;
        // SAFETY: the types are those of the library's C declarations, and
        // the library stays loaded for as long as the process runs.
        let api = unsafe {
            let init: Init = *library.get(b"pw_init\0")?;
            init(std::ptr::null_mut(), std::ptr::null_mut());
            Self {
                loop_new: *library.get(b"pw_thread_loop_new\0")?,
                loop_get: *library.get(b"pw_thread_loop_get_loop\0")?,
                loop_start: *library.get(b"pw_thread_loop_start\0")?,
                loop_stop: *library.get(b"pw_thread_loop_stop\0")?,
                loop_lock: *library.get(b"pw_thread_loop_lock\0")?,
                loop_unlock: *library.get(b"pw_thread_loop_unlock\0")?,
                loop_destroy: *library.get(b"pw_thread_loop_destroy\0")?,
                context_new: *library.get(b"pw_context_new\0")?,
                context_destroy: *library.get(b"pw_context_destroy\0")?,
                connect_fd: *library.get(b"pw_context_connect_fd\0")?,
                core_disconnect: *library.get(b"pw_core_disconnect\0")?,
                properties_new: *library.get(b"pw_properties_new_string\0")?,
                stream_new: *library.get(b"pw_stream_new\0")?,
                add_listener: *library.get(b"pw_stream_add_listener\0")?,
                stream_connect: *library.get(b"pw_stream_connect\0")?,
                update_params: *library.get(b"pw_stream_update_params\0")?,
                stream_destroy: *library.get(b"pw_stream_destroy\0")?,
                dequeue: *library.get(b"pw_stream_dequeue_buffer\0")?,
                queue: *library.get(b"pw_stream_queue_buffer\0")?,
                _library: library,
            }
        };
        Ok(api)
    }
}

#[repr(C)]
struct Hook {
    words: [usize; 6],
}

#[repr(C)]
struct Events {
    version: u32,
    destroy: Option<unsafe extern "C" fn(Pointer)>,
    state_changed: Option<unsafe extern "C" fn(Pointer, c_int, c_int, *const c_char)>,
    control_info: Option<unsafe extern "C" fn(Pointer, u32, *const c_void)>,
    io_changed: Option<unsafe extern "C" fn(Pointer, u32, Pointer, u32)>,
    param_changed: Option<unsafe extern "C" fn(Pointer, u32, *const c_void)>,
    add_buffer: Option<unsafe extern "C" fn(Pointer, *mut Buffer)>,
    remove_buffer: Option<unsafe extern "C" fn(Pointer, *mut Buffer)>,
    process: Option<unsafe extern "C" fn(Pointer)>,
    drained: Option<unsafe extern "C" fn(Pointer)>,
}

static EVENTS: Events = Events {
    version: 0,
    destroy: None,
    state_changed: Some(state_changed),
    control_info: None,
    io_changed: None,
    param_changed: Some(param_changed),
    add_buffer: Some(add_buffer),
    remove_buffer: Some(remove_buffer),
    process: Some(process),
    drained: None,
};

#[repr(C)]
struct Buffer {
    buffer: *mut SpaBuffer,
}

#[repr(C)]
struct SpaBuffer {
    n_metas: u32,
    n_datas: u32,
    metas: *mut c_void,
    datas: *mut SpaData,
}

#[repr(C)]
struct SpaData {
    kind: u32,
    flags: u32,
    fd: i64,
    mapoffset: u32,
    maxsize: u32,
    data: *mut c_void,
    chunk: *mut Chunk,
}

#[repr(C)]
struct Chunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Format {
    width: usize,
    height: usize,
    layout: Option<Layout>,
}

struct Frame {
    buffer: *mut Buffer,
    pixels: *const [u8],
    size: (usize, usize),
    stride: usize,
    layout: Layout,
}

impl Frame {
    unsafe fn read(&self) -> Picture {
        // SAFETY: the caller holds the buffer, so its block stays mapped and
        // unchanged, and `find` checked that the picture lies within it.
        let pixels = unsafe { &*self.pixels };
        Picture::read(pixels, self.size, self.stride, self.layout)
    }
}

enum Fresh {
    Held(Frame),
    Read(Picture),
}

#[derive(Default)]
struct Slot {
    fresh: Option<Fresh>,
    buffers: usize,
    format: Option<Format>,
    streaming: bool,
    paused: Option<Instant>,
    ended: Option<String>,
}

struct Shared {
    api: &'static Api,
    stream: Pointer,
    slot: Mutex<Slot>,
    ready: Condvar,
}

impl Shared {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self, problem: String) {
        let mut slot = self.slot();
        if slot.ended.is_none() {
            slot.ended = Some(problem);
        }
        drop(slot);
        self.ready.notify_all();
    }
}

pub(super) struct Stream {
    api: &'static Api,
    looper: Pointer,
    context: Pointer,
    core: Pointer,
    stream: Pointer,
    started: bool,
    hook: *mut Hook,
    shared: *mut Shared,
}

fn trouble(what: &str) -> String {
    // i18n: why the screen cannot be captured; {0} is what went wrong, in PipeWire's words
    trf("PipeWire did not open the screen: {0}", &[&what])
}

fn unreadable() -> String {
    // i18n: why the screen cannot be captured
    tr("the desktop sends the screen in a form Coldplate cannot read")
}

impl Stream {
    pub(super) fn open(api: &'static Api, remote: OwnedFd, node: u32) -> Result<Self, String> {
        let mut opened = Self {
            api,
            looper: std::ptr::null_mut(),
            context: std::ptr::null_mut(),
            core: std::ptr::null_mut(),
            stream: std::ptr::null_mut(),
            started: false,
            hook: Box::into_raw(Box::new(Hook { words: [0; 6] })),
            shared: Box::into_raw(Box::new(Shared {
                api,
                stream: std::ptr::null_mut(),
                slot: Mutex::default(),
                ready: Condvar::new(),
            })),
        };
        let params = enum_format();
        // SAFETY: each handle comes from the call before it and is checked
        // for null; PipeWire's thread starts only once all are made.
        unsafe {
            opened.looper = (api.loop_new)(c"coldplate-screen".as_ptr(), std::ptr::null());
            if opened.looper.is_null() {
                return Err(trouble("pw_thread_loop_new"));
            }
            let looper = (api.loop_get)(opened.looper);
            opened.context = (api.context_new)(looper, std::ptr::null_mut(), 0);
            if opened.context.is_null() {
                return Err(trouble("pw_context_new"));
            }
            opened.core = (api.connect_fd)(
                opened.context,
                remote.into_raw_fd(),
                std::ptr::null_mut(),
                0,
            );
            if opened.core.is_null() {
                return Err(trouble(&std::io::Error::last_os_error().to_string()));
            }
            let properties = (api.properties_new)(
                c"media.type=Video media.category=Capture media.role=Screen \
                    node.name=coldplate-screen node.dont-reconnect=true node.dont-fallback=true"
                    .as_ptr(),
            );
            opened.stream = (api.stream_new)(opened.core, c"Coldplate".as_ptr(), properties);
            if opened.stream.is_null() {
                return Err(trouble("pw_stream_new"));
            }
            (*opened.shared).stream = opened.stream;
            (api.add_listener)(
                opened.stream,
                opened.hook,
                &raw const EVENTS,
                opened.shared.cast(),
            );
            let pod: *const c_void = params.as_ptr().cast();
            let result = (api.stream_connect)(
                opened.stream,
                INPUT,
                node,
                AUTOCONNECT | MAP_BUFFERS,
                &raw const pod,
                1,
            );
            if result < 0 {
                return Err(trouble(
                    &std::io::Error::from_raw_os_error(-result).to_string(),
                ));
            }
            let result = (api.loop_start)(opened.looper);
            if result < 0 {
                return Err(trouble(
                    &std::io::Error::from_raw_os_error(-result).to_string(),
                ));
            }
        }
        opened.started = true;
        Ok(opened)
    }

    fn shared(&self) -> &Shared {
        // SAFETY: `shared` is made in `open` and freed only in `drop`.
        unsafe { &*self.shared }
    }

    pub(super) fn ready(&self, wait: Duration) -> Result<bool, String> {
        let shared = self.shared();
        let (slot, _) = shared
            .ready
            .wait_timeout_while(shared.slot(), wait, |slot| {
                slot.fresh.is_none() && slot.ended.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        if slot.fresh.is_some() {
            return Ok(true);
        }
        if let Some(problem) = &slot.ended {
            return Err(problem.clone());
        }
        if slot.paused.is_some_and(|since| since.elapsed() > STALLED) {
            return Err(super::ended());
        }
        Ok(false)
    }

    pub(super) fn take(&self) -> Option<Picture> {
        let api = self.api;
        // SAFETY: the loop lives as long as `self`, and this thread is not
        // the loop's own.
        unsafe { (api.loop_lock)(self.looper) };
        let fresh = self.shared().slot().fresh.take();
        let picture = fresh.map(|fresh| match fresh {
            Fresh::Read(picture) => picture,
            Fresh::Held(frame) => {
                // SAFETY: the locked loop cannot remove the held buffer,
                // which then goes back to its stream, once.
                unsafe {
                    let picture = frame.read();
                    (api.queue)(self.stream, frame.buffer);
                    picture
                }
            }
        });
        // SAFETY: this thread locked the loop above.
        unsafe { (api.loop_unlock)(self.looper) };
        picture
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let api = self.api;
        // SAFETY: PipeWire's thread is stopped first, so nothing else uses
        // the handles; each is freed once, the newest first, the boxes last.
        unsafe {
            if self.started {
                (api.loop_stop)(self.looper);
            }
            if !self.stream.is_null() {
                (api.stream_destroy)(self.stream);
            }
            if !self.core.is_null() {
                (api.core_disconnect)(self.core);
            }
            if !self.context.is_null() {
                (api.context_destroy)(self.context);
            }
            if !self.looper.is_null() {
                (api.loop_destroy)(self.looper);
            }
            drop(Box::from_raw(self.hook));
            drop(Box::from_raw(self.shared));
        }
    }
}

unsafe extern "C" fn state_changed(data: Pointer, _old: c_int, state: c_int, error: *const c_char) {
    // SAFETY: `data` is the `Shared` the stream was given, which outlives it.
    let shared = unsafe { &*data.cast::<Shared>() };
    match state {
        STATE_STREAMING => {
            let mut slot = shared.slot();
            slot.streaming = true;
            slot.paused = None;
        }
        STATE_PAUSED => {
            let mut slot = shared.slot();
            if slot.streaming {
                slot.paused = Some(Instant::now());
            }
        }
        STATE_ERROR | STATE_UNCONNECTED if shared.slot().streaming => shared.end(super::ended()),
        STATE_ERROR => {
            let said = if error.is_null() {
                String::new()
            } else {
                // SAFETY: PipeWire passes a valid C string for the call.
                unsafe { CStr::from_ptr(error) }
                    .to_string_lossy()
                    .into_owned()
            };
            shared.end(trouble(&said));
        }
        _ => {}
    }
}

unsafe extern "C" fn param_changed(data: Pointer, id: u32, param: *const c_void) {
    // SAFETY: `data` is the `Shared` the stream was given, which outlives it.
    let shared = unsafe { &*data.cast::<Shared>() };
    if id != PARAM_FORMAT {
        return;
    }
    let format = if param.is_null() {
        None
    } else {
        // SAFETY: a POD begins with its body's size, and its body follows.
        let bytes = unsafe {
            let size = param.cast::<u32>().read_unaligned() as usize;
            std::slice::from_raw_parts(param.cast::<u8>(), size.saturating_add(8))
        };
        read_format(bytes)
    };
    let usable = match format {
        Some(Format { layout: None, .. }) => Err(unreadable()),
        Some(Format { width, height, .. }) => super::check_size(width, height).map(|()| format),
        None => Ok(None),
    };
    match usable {
        Ok(format) => {
            shared.slot().format = format;
            if format.is_some() {
                ask_for_buffers(shared);
            }
        }
        Err(problem) => {
            shared.slot().format = None;
            shared.end(problem);
        }
    }
}

fn ask_for_buffers(shared: &Shared) {
    let offers = [at_least(ENOUGH_TO_HOLD_ONE + 1), at_least(1)];
    let pods = offers.each_ref().map(|pod| pod.as_ptr().cast::<c_void>());
    // SAFETY: the stream is valid while its callbacks run, and PipeWire
    // copies the two PODs during the call.
    unsafe { (shared.api.update_params)(shared.stream, pods.as_ptr(), pods.len() as u32) };
}

unsafe extern "C" fn add_buffer(data: Pointer, _buffer: *mut Buffer) {
    // SAFETY: `data` is the `Shared` the stream was given, which outlives it.
    let shared = unsafe { &*data.cast::<Shared>() };
    shared.slot().buffers += 1;
}

unsafe extern "C" fn remove_buffer(data: Pointer, buffer: *mut Buffer) {
    // SAFETY: `data` is the `Shared` the stream was given, which outlives it.
    let shared = unsafe { &*data.cast::<Shared>() };
    let mut slot = shared.slot();
    slot.buffers = slot.buffers.saturating_sub(1);
    if let Some(Fresh::Held(frame)) = &slot.fresh
        && frame.buffer == buffer
    {
        // SAFETY: PipeWire unmaps the buffer only after this call.
        let picture = unsafe { frame.read() };
        slot.fresh = Some(Fresh::Read(picture));
    }
}

unsafe extern "C" fn process(data: Pointer) {
    // SAFETY: `data` is the `Shared` the stream was given, which outlives it.
    let shared = unsafe { &*data.cast::<Shared>() };
    let api = shared.api;
    // SAFETY: the stream is valid while its callbacks run.
    let buffer = unsafe { (api.dequeue)(shared.stream) };
    if buffer.is_null() {
        return;
    }
    // SAFETY: each buffer given here was dequeued from the stream and goes
    // back to it once.
    let give_back = |buffer| unsafe { (api.queue)(shared.stream, buffer) };
    let (format, hold) = {
        let slot = shared.slot();
        let format = slot.format.filter(|_| slot.ended.is_none());
        (format, slot.buffers >= ENOUGH_TO_HOLD_ONE)
    };
    let Some(format) = format else {
        give_back(buffer);
        return;
    };
    // SAFETY: the buffer was dequeued from the stream and is ours until it
    // is queued again.
    let frame = match unsafe { find(buffer, format) } {
        Found::Frame(frame) => frame,
        Found::Nothing => {
            give_back(buffer);
            return;
        }
        Found::Unreadable => {
            give_back(buffer);
            shared.end(unreadable());
            return;
        }
    };
    let fresh = if hold {
        Fresh::Held(frame)
    } else {
        // SAFETY: the buffer is still ours.
        let picture = unsafe { frame.read() };
        give_back(buffer);
        Fresh::Read(picture)
    };
    let previous = shared.slot().fresh.replace(fresh);
    shared.ready.notify_all();
    if let Some(Fresh::Held(frame)) = previous {
        give_back(frame.buffer);
    }
}

enum Found {
    Frame(Frame),
    Nothing,
    Unreadable,
}

unsafe fn find(buffer: *mut Buffer, format: Format) -> Found {
    let Some(layout) = format.layout else {
        return Found::Unreadable;
    };
    // SAFETY: a dequeued buffer points to its SPA buffer, whose first data
    // block and chunk stay valid until the buffer is queued again.
    let blocks = unsafe {
        (*buffer).buffer.as_ref().and_then(|spa| {
            if spa.n_datas == 0 {
                return None;
            }
            let data = spa.datas.as_ref()?;
            Some((data, data.chunk.as_ref()?))
        })
    };
    let Some((data, chunk)) = blocks else {
        return Found::Nothing;
    };
    if data.data.is_null() {
        return Found::Unreadable;
    }
    if chunk.size == 0 || chunk.flags & CHUNK_CORRUPTED != 0 {
        return Found::Nothing;
    }
    let (width, height) = (format.width, format.height);
    let row = width.saturating_mul(layout.bytes);
    let stride = match usize::try_from(chunk.stride) {
        Ok(0) | Err(_) => row,
        Ok(stride) => stride,
    };
    let maxsize = data.maxsize as usize;
    let offset = chunk.offset as usize % maxsize.max(1);
    let needed = height
        .checked_sub(1)
        .and_then(|rows| stride.checked_mul(rows))
        .and_then(|before| before.checked_add(row));
    let Some(needed) =
        needed.filter(|needed| stride >= row && offset.saturating_add(*needed) <= maxsize)
    else {
        return Found::Nothing;
    };
    // SAFETY: the mapped block holds `maxsize` bytes, and the picture lies
    // within them, as checked above.
    let first = unsafe { data.data.cast::<u8>().add(offset) };
    Found::Frame(Frame {
        buffer,
        pixels: std::ptr::slice_from_raw_parts(first, needed),
        size: (width, height),
        stride,
        layout,
    })
}

fn words(pod: &[u8], at: usize) -> Option<u32> {
    let bytes = pod.get(at..at + 4)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

fn first_value(pod: &[u8], at: usize) -> Option<(u32, usize)> {
    let kind = words(pod, at + 4)?;
    if kind == POD_CHOICE {
        Some((words(pod, at + 20)?, at + 24))
    } else {
        Some((kind, at + 8))
    }
}

fn read_format(pod: &[u8]) -> Option<Format> {
    if words(pod, 4)? != POD_OBJECT || words(pod, 8)? != OBJECT_FORMAT {
        return None;
    }
    let end = (words(pod, 0)? as usize + 8).min(pod.len());
    let mut at = 16;
    let (mut video, mut raw, mut modifier) = (false, false, false);
    let mut format = None;
    let mut size = None;
    while at + 16 <= end {
        let key = words(pod, at)?;
        let value = at + 8;
        let length = words(pod, value)? as usize;
        let (kind, body) = first_value(pod, value)?;
        match (key, kind) {
            (FORMAT_MEDIA_TYPE, POD_ID) => video = words(pod, body)? == MEDIA_VIDEO,
            (FORMAT_MEDIA_SUBTYPE, POD_ID) => raw = words(pod, body)? == SUBTYPE_RAW,
            (FORMAT_VIDEO_FORMAT, POD_ID) => format = Some(words(pod, body)?),
            (FORMAT_VIDEO_MODIFIER, _) => modifier = true,
            (FORMAT_VIDEO_SIZE, POD_RECTANGLE) => {
                size = Some((words(pod, body)? as usize, words(pod, body + 4)? as usize));
            }
            _ => {}
        }
        at = value + 8 + length.next_multiple_of(8);
    }
    let (width, height) = size?;
    if !video || !raw {
        return None;
    }
    let layout = FORMATS
        .iter()
        .find(|(id, _)| Some(*id) == format)
        .map(|(_, layout)| *layout)
        .filter(|_| !modifier);
    Some(Format {
        width,
        height,
        layout,
    })
}

struct Pod(Vec<u32>);

impl Pod {
    fn property(&mut self, key: u32, value: &[u32]) {
        self.0.extend([key, 0]);
        self.0.extend(value);
        if self.0.len() % 2 == 1 {
            self.0.push(0);
        }
    }

    fn finish(mut self) -> Vec<u32> {
        self.0[0] = 4 * (self.0.len() as u32 - 2);
        self.0
    }
}

fn id(value: u32) -> [u32; 3] {
    [4, POD_ID, value]
}

fn choice(kind: u32, child: u32, child_size: u32, values: &[u32]) -> Vec<u32> {
    let size = 16 + 4 * values.len() as u32;
    let mut pod = vec![size, POD_CHOICE, kind, 0, child_size, child];
    pod.extend(values);
    pod
}

fn enum_format() -> Vec<u32> {
    let mut pod = Pod(vec![0, POD_OBJECT, OBJECT_FORMAT, PARAM_ENUM_FORMAT]);
    pod.property(FORMAT_MEDIA_TYPE, &id(MEDIA_VIDEO));
    pod.property(FORMAT_MEDIA_SUBTYPE, &id(SUBTYPE_RAW));
    let mut formats = vec![FORMATS[0].0];
    formats.extend(FORMATS.iter().map(|(format, _)| *format));
    pod.property(
        FORMAT_VIDEO_FORMAT,
        &choice(CHOICE_ENUM, POD_ID, 4, &formats),
    );
    let longest = super::LONGEST_SIDE as u32;
    pod.property(
        FORMAT_VIDEO_SIZE,
        &choice(
            CHOICE_RANGE,
            POD_RECTANGLE,
            8,
            &[1920, 1080, 1, 1, longest, longest],
        ),
    );
    pod.property(
        FORMAT_VIDEO_FRAMERATE,
        &choice(CHOICE_RANGE, POD_FRACTION, 8, &[30, 1, 0, 1, 1000, 1]),
    );
    pod.finish()
}

fn at_least(buffers: usize) -> Vec<u32> {
    const DESKTOP_DECIDES: u32 = 0;
    let range = [DESKTOP_DECIDES, buffers as u32, i32::MAX as u32];
    let mut pod = Pod(vec![0, POD_OBJECT, OBJECT_BUFFERS, PARAM_BUFFERS]);
    pod.property(BUFFERS_COUNT, &choice(CHOICE_RANGE, POD_INT, 4, &range));
    pod.finish()
}
