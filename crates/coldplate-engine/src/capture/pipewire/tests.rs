use std::collections::VecDeque;

use super::super::tests::noise;
use super::*;

const SIZE: (usize, usize) = (24, 16);
const BYTES: usize = SIZE.0 * SIZE.1 * 4;

struct Desktop {
    waiting: VecDeque<*mut Buffer>,
    returned: Vec<*mut Buffer>,
    locked: bool,
    unlocked_returns: usize,
}

unsafe extern "C" fn lock(looper: Pointer) {
    // SAFETY: the test passes its own `Desktop` as the loop.
    unsafe { (*looper.cast::<Desktop>()).locked = true };
}

unsafe extern "C" fn unlock(looper: Pointer) {
    // SAFETY: the test passes its own `Desktop` as the loop.
    unsafe { (*looper.cast::<Desktop>()).locked = false };
}

unsafe extern "C" fn dequeue(stream: Pointer) -> *mut Buffer {
    // SAFETY: the test passes its own `Desktop` as the stream.
    let desktop = unsafe { &mut *stream.cast::<Desktop>() };
    desktop.waiting.pop_front().unwrap_or(std::ptr::null_mut())
}

unsafe extern "C" fn queue(stream: Pointer, buffer: *mut Buffer) -> c_int {
    // SAFETY: the test passes its own `Desktop` as the stream.
    let desktop = unsafe { &mut *stream.cast::<Desktop>() };
    desktop.returned.push(buffer);
    desktop.unlocked_returns += usize::from(!desktop.locked);
    0
}

unsafe extern "C" fn nothing(_: Pointer) {}

unsafe extern "C" fn no_result(_: Pointer) -> c_int {
    0
}

unsafe extern "C" fn no_pointer(_: Pointer) -> Pointer {
    std::ptr::null_mut()
}

unsafe extern "C" fn no_loop(_: *const c_char, _: *const c_void) -> Pointer {
    std::ptr::null_mut()
}

unsafe extern "C" fn no_context(_: Pointer, _: Pointer, _: usize) -> Pointer {
    std::ptr::null_mut()
}

unsafe extern "C" fn no_core(_: Pointer, _: c_int, _: Pointer, _: usize) -> Pointer {
    std::ptr::null_mut()
}

unsafe extern "C" fn no_properties(_: *const c_char) -> Pointer {
    std::ptr::null_mut()
}

unsafe extern "C" fn no_stream(_: Pointer, _: *const c_char, _: Pointer) -> Pointer {
    std::ptr::null_mut()
}

unsafe extern "C" fn no_listener(_: Pointer, _: *mut Hook, _: *const Events, _: Pointer) {}

unsafe extern "C" fn no_connection(
    _: Pointer,
    _: c_int,
    _: u32,
    _: c_int,
    _: *const *const c_void,
    _: u32,
) -> c_int {
    0
}

unsafe extern "C" fn no_params(_: Pointer, _: *const *const c_void, _: u32) -> c_int {
    0
}

fn api() -> &'static Api {
    Box::leak(Box::new(Api {
        loop_new: no_loop,
        loop_get: no_pointer,
        loop_start: no_result,
        loop_stop: nothing,
        loop_lock: lock,
        loop_unlock: unlock,
        loop_destroy: nothing,
        context_new: no_context,
        context_destroy: nothing,
        connect_fd: no_core,
        core_disconnect: no_result,
        properties_new: no_properties,
        stream_new: no_stream,
        add_listener: no_listener,
        stream_connect: no_connection,
        update_params: no_params,
        stream_destroy: nothing,
        dequeue,
        queue,
        _library: libloading::os::unix::Library::this().into(),
    }))
}

struct Share {
    desktop: *mut Desktop,
    stream: Stream,
}

impl Share {
    fn new(buffers: usize) -> Self {
        let desktop = Box::into_raw(Box::new(Desktop {
            waiting: VecDeque::new(),
            returned: Vec::new(),
            locked: false,
            unlocked_returns: 0,
        }));
        let api = api();
        let stream = Stream {
            api,
            looper: desktop.cast(),
            context: std::ptr::null_mut(),
            core: std::ptr::null_mut(),
            stream: desktop.cast(),
            started: false,
            hook: Box::into_raw(Box::new(Hook { words: [0; 6] })),
            shared: Box::into_raw(Box::new(Shared {
                api,
                stream: desktop.cast(),
                slot: Mutex::default(),
                ready: Condvar::new(),
            })),
        };
        stream.shared().slot().format = Some(Format {
            width: SIZE.0,
            height: SIZE.1,
            layout: Some(FORMATS[0].1),
        });
        for _ in 0..buffers {
            // SAFETY: the callback ignores the buffer.
            unsafe { add_buffer(stream.shared.cast(), std::ptr::null_mut()) };
        }
        Self { desktop, stream }
    }

    fn deliver(&self, buffer: *mut Buffer) {
        // SAFETY: only this thread uses the stand-in, and `shared` lives as
        // long as the stream.
        unsafe {
            (*self.desktop).waiting.push_back(buffer);
            lock(self.desktop.cast());
            process(self.stream.shared.cast());
            unlock(self.desktop.cast());
        }
    }

    fn remove(&self, buffer: *mut Buffer) {
        // SAFETY: `shared` lives as long as the stream.
        unsafe { remove_buffer(self.stream.shared.cast(), buffer) };
    }

    fn returned(&self) -> Vec<*mut Buffer> {
        // SAFETY: only this thread uses the stand-in.
        unsafe { std::mem::take(&mut (*self.desktop).returned) }
    }

    fn next(&self) -> Result<Option<Picture>, String> {
        let ready = self.stream.ready(Duration::ZERO)?;
        Ok(ready.then(|| self.stream.take()).flatten())
    }
}

fn buffer(pixels: &mut [u8], size: u32) -> *mut Buffer {
    let chunk = Box::leak(Box::new(Chunk {
        offset: 0,
        size,
        stride: (SIZE.0 * 4) as i32,
        flags: 0,
    }));
    let data = Box::leak(Box::new(SpaData {
        kind: 0,
        flags: 0,
        fd: -1,
        mapoffset: 0,
        maxsize: pixels.len() as u32,
        data: pixels.as_mut_ptr().cast(),
        chunk,
    }));
    let spa = Box::leak(Box::new(SpaBuffer {
        n_metas: 0,
        n_datas: 1,
        metas: std::ptr::null_mut(),
        datas: data,
    }));
    Box::leak(Box::new(Buffer { buffer: spa }))
}

fn placed(pixels: &'static mut [u8], offset: u32, stride: i32) -> *mut Buffer {
    let size = pixels.len() as u32 - offset;
    let buffer = buffer(pixels, size);
    // SAFETY: `buffer` has just made each part, and nothing else uses them.
    unsafe {
        let chunk = (*(*(*buffer).buffer).datas).chunk;
        (*chunk).offset = offset;
        (*chunk).stride = stride;
    }
    buffer
}

fn frame(seed: u32) -> (*mut Buffer, Picture) {
    let pixels = noise(BYTES, seed).leak();
    let picture = Picture::read(pixels, SIZE, SIZE.0 * 4, FORMATS[0].1);
    (buffer(pixels, BYTES as u32), picture)
}

#[test]
fn the_reader_gets_the_newest_frame_and_every_buffer_goes_back_once() {
    let share = Share::new(3);
    let (first, _) = frame(1);
    let (second, _) = frame(2);
    let (third, picture) = frame(3);
    share.deliver(first);
    assert!(share.returned().is_empty());
    share.deliver(second);
    assert_eq!(share.returned(), [first]);
    share.deliver(third);
    assert_eq!(share.returned(), [second]);
    assert_eq!(share.next(), Ok(Some(picture)));
    assert_eq!(share.returned(), [third]);
    assert_eq!(share.next(), Ok(None));
}

#[test]
fn a_desktop_with_few_buffers_gets_each_one_back_at_once() {
    let share = Share::new(2);
    let (first, _) = frame(1);
    let (second, picture) = frame(2);
    share.deliver(first);
    assert_eq!(share.returned(), [first]);
    share.deliver(second);
    assert_eq!(share.returned(), [second]);
    assert_eq!(share.next(), Ok(Some(picture)));
    assert!(share.returned().is_empty());
}

#[test]
fn an_empty_or_short_buffer_leaves_the_frame_before_it() {
    let share = Share::new(3);
    let (first, picture) = frame(1);
    let empty = buffer(vec![0; BYTES].leak(), 0);
    let short = buffer(vec![0; BYTES - 1].leak(), BYTES as u32);
    share.deliver(first);
    share.deliver(empty);
    share.deliver(short);
    assert_eq!(share.returned(), [empty, short]);
    assert_eq!(share.next(), Ok(Some(picture)));
}

#[test]
fn a_removed_buffer_leaves_its_picture_before_the_share_ends() {
    let share = Share::new(3);
    let (held, picture) = frame(1);
    share.deliver(held);
    share.remove(held);
    share.stream.shared().end("ended".to_owned());
    let (late, _) = frame(2);
    share.deliver(late);
    assert_eq!(share.returned(), [late]);
    assert_eq!(share.next(), Ok(Some(picture)));
    assert_eq!(share.next(), Err("ended".to_owned()));
}

#[test]
fn an_offset_padded_rows_and_a_negative_stride_find_the_picture() {
    let share = Share::new(3);
    let row = SIZE.0 * 4;
    for (offset, stride, step) in [
        (64, row as i32, row),
        (0, row as i32 + 32, row + 32),
        (64, row as i32 + 32, row + 32),
        (0, -(row as i32), row),
    ] {
        let pixels = noise(offset + step * SIZE.1, 7);
        let picture = Picture::read(&pixels[offset..], SIZE, step, FORMATS[0].1);
        share.deliver(placed(pixels.leak(), offset as u32, stride));
        assert_eq!(share.next(), Ok(Some(picture)), "{offset} {stride}");
    }
}

#[test]
fn a_desktop_that_drops_to_two_buffers_gets_each_one_back_at_once() {
    let share = Share::new(3);
    share.remove(std::ptr::null_mut());
    let (only, _) = frame(1);
    share.deliver(only);
    assert_eq!(share.returned(), [only]);
}

#[test]
fn the_reader_returns_a_kept_buffer_only_while_the_loop_is_locked() {
    let share = Share::new(3);
    let (kept, _) = frame(1);
    share.deliver(kept);
    assert!(matches!(share.next(), Ok(Some(_))));
    assert_eq!(share.returned(), [kept]);
    // SAFETY: only this thread uses the stand-in.
    let desktop = unsafe { &*share.desktop };
    assert_eq!((desktop.unlocked_returns, desktop.locked), (0, false));
}
