use std::fs::File;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use x11rb::connection::Connection as _;
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, VisualClass, Window};
use x11rb::rust_connection::RustConnection;

use super::{BLOCK, Layout, PACE, Picture, RGB, TICK};

fn refused(error: &impl std::fmt::Display) -> String {
    // i18n: why the screen cannot be captured; {0} is what the X server said went wrong
    trf("the X display refused the screen picture: {0}", &[error])
}

fn unreadable() -> String {
    // i18n: why the screen cannot be captured
    tr("the X display uses colours Coldplate cannot read")
}

#[derive(Debug, Clone, Copy)]
enum Pixels {
    Bytes(Layout),
    Masks {
        bytes: usize,
        first_high: bool,
        masks: [u32; 3],
    },
}

struct Screen {
    root: Window,
    depth: u8,
    bits: usize,
    pad: usize,
    pixels: Pixels,
}

struct Segment {
    id: shm::Seg,
    size: usize,
    memory: *mut libc::c_void,
    _file: File,
}

impl Segment {
    fn new(connection: &RustConnection, size: usize) -> Option<Self> {
        // SAFETY: the name is a valid C string; the descriptor returned is
        // checked and then owned by the `File`.
        let file = unsafe {
            let fd = libc::memfd_create(c"coldplate-screen".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                return None;
            }
            File::from(OwnedFd::from_raw_fd(fd))
        };
        file.set_len(size as u64).ok()?;
        // SAFETY: the descriptor is open and `size` bytes long; the mapping
        // is unmapped once, when the segment drops.
        let memory = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if memory == libc::MAP_FAILED {
            return None;
        }
        let mut segment = Self {
            id: 0,
            size,
            memory,
            _file: file,
        };
        segment.id = connection.generate_id().ok()?;
        let shared: OwnedFd = segment._file.try_clone().ok()?.into();
        connection
            .shm_attach_fd(segment.id, shared, false)
            .ok()?
            .check()
            .ok()?;
        Some(segment)
    }

    fn bytes(&self, length: usize) -> &[u8] {
        // SAFETY: the mapping holds `size` bytes and stays until the segment
        // drops; the X server writes to it only while a request is answered.
        unsafe { std::slice::from_raw_parts(self.memory.cast::<u8>(), length.min(self.size)) }
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        // SAFETY: the mapping was made by `mmap` with this size, once.
        unsafe { libc::munmap(self.memory, self.size) };
    }
}

pub(super) fn run(stop: &AtomicBool, publish: &mut impl FnMut(Picture)) -> Result<(), String> {
    let (connection, number) = x11rb::connect(None).map_err(|error| {
        // i18n: why the screen cannot be captured; {0} is what the system said went wrong
        trf("the X display cannot be reached: {0}", &[&error])
    })?;
    let screen = screen(&connection, number)?;
    let mut shared = connection
        .shm_query_version()
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .is_some_and(|version| (version.major_version, version.minor_version) >= (1, 2));
    let mut segment: Option<Segment> = None;
    let mut failed_before = false;
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        match grab(&connection, &screen, &mut shared, &mut segment) {
            Ok(_) if stop.load(Ordering::Relaxed) => break,
            Ok(picture) => {
                failed_before = false;
                publish(picture);
            }
            Err(Grab::Fatal(problem)) => return Err(problem),
            Err(Grab::Again(problem)) if failed_before => return Err(problem),
            Err(Grab::Again(_)) => failed_before = true,
        }
        while !stop.load(Ordering::Relaxed) {
            let Some(left) = PACE.checked_sub(began.elapsed()) else {
                break;
            };
            std::thread::sleep(left.min(TICK));
        }
    }
    if let Some(segment) = segment.take() {
        let _ = connection.shm_detach(segment.id);
        let _ = connection.flush();
    }
    Ok(())
}

fn screen(connection: &RustConnection, number: usize) -> Result<Screen, String> {
    let setup = connection.setup();
    let root = setup.roots.get(number).ok_or_else(unreadable)?;
    let visual = root
        .allowed_depths
        .iter()
        .flat_map(|depth| &depth.visuals)
        .find(|visual| visual.visual_id == root.root_visual)
        .filter(|visual| {
            visual.class == VisualClass::TRUE_COLOR || visual.class == VisualClass::DIRECT_COLOR
        })
        .ok_or_else(unreadable)?;
    let format = setup
        .pixmap_formats
        .iter()
        .find(|format| format.depth == root.root_depth)
        .ok_or_else(unreadable)?;
    let bits = usize::from(format.bits_per_pixel);
    if ![16, 24, 32].contains(&bits) {
        return Err(unreadable());
    }
    let bytes = bits / 8;
    let first_high = setup.image_byte_order == ImageOrder::MSB_FIRST;
    let masks = [visual.red_mask, visual.green_mask, visual.blue_mask];
    if masks.contains(&0) {
        return Err(unreadable());
    }
    let byte_of = |mask: u32| {
        let shift = mask.trailing_zeros() as usize;
        (mask.count_ones() == 8 && shift.is_multiple_of(8) && shift / 8 < bytes).then(|| {
            if first_high {
                bytes - 1 - shift / 8
            } else {
                shift / 8
            }
        })
    };
    let pixels = match (byte_of(masks[0]), byte_of(masks[1]), byte_of(masks[2])) {
        (Some(red), Some(green), Some(blue)) if bytes > 2 => Pixels::Bytes(Layout {
            bytes,
            red,
            green,
            blue,
        }),
        _ => Pixels::Masks {
            bytes,
            first_high,
            masks,
        },
    };
    Ok(Screen {
        root: root.root,
        depth: root.root_depth,
        bits,
        pad: usize::from(format.scanline_pad).max(8),
        pixels,
    })
}

enum Grab {
    Again(String),
    Fatal(String),
}

fn grab(
    connection: &RustConnection,
    screen: &Screen,
    shared: &mut bool,
    segment: &mut Option<Segment>,
) -> Result<Picture, Grab> {
    let geometry = connection
        .get_geometry(screen.root)
        .map_err(|error| Grab::Fatal(refused(&error)))?
        .reply()
        .map_err(|error| Grab::Fatal(refused(&error)))?;
    let (width, height) = (usize::from(geometry.width), usize::from(geometry.height));
    super::check_size(width, height).map_err(Grab::Fatal)?;
    let stride = (width * screen.bits).div_ceil(screen.pad) * screen.pad / 8;
    let row = width * screen.bits / 8;
    let needed = stride * (height - 1) + row;
    let size = stride * height;
    if *shared && segment.as_ref().is_none_or(|segment| segment.size < size) {
        if let Some(old) = segment.take() {
            let _ = connection.shm_detach(old.id);
        }
        *segment = Segment::new(connection, size);
        *shared = segment.is_some();
    }
    let answered = match segment.as_ref() {
        Some(segment) => connection
            .shm_get_image(
                screen.root,
                0,
                0,
                geometry.width,
                geometry.height,
                u32::MAX,
                ImageFormat::Z_PIXMAP.into(),
                segment.id,
                0,
            )
            .map_err(|error| Grab::Fatal(refused(&error)))?
            .reply()
            .ok()
            .filter(|reply| reply.depth == screen.depth && reply.size as usize >= needed)
            .is_some(),
        None => false,
    };
    if !answered && let Some(old) = segment.take() {
        let _ = connection.shm_detach(old.id);
        *shared = false;
    }
    let image = match segment.as_ref() {
        Some(segment) => Image::Shared(segment.bytes(needed)),
        None => {
            let reply = connection
                .get_image(
                    ImageFormat::Z_PIXMAP,
                    screen.root,
                    0,
                    0,
                    geometry.width,
                    geometry.height,
                    u32::MAX,
                )
                .map_err(|error| Grab::Fatal(refused(&error)))?
                .reply()
                .map_err(|error| Grab::Again(refused(&error)))?;
            if reply.depth != screen.depth || reply.data.len() < needed {
                return Err(Grab::Again(unreadable()));
            }
            Image::Owned(reply.data)
        }
    };
    let source = match &image {
        Image::Shared(bytes) => bytes,
        Image::Owned(bytes) => bytes.as_slice(),
    };
    Ok(read(source, (width, height), stride, screen.pixels))
}

fn read(source: &[u8], (width, height): (usize, usize), stride: usize, pixels: Pixels) -> Picture {
    match pixels {
        Pixels::Bytes(layout) => Picture::read(source, (width, height), stride, layout),
        Pixels::Masks {
            bytes,
            first_high,
            masks,
        } => {
            let mut picture = Picture::empty((width, height));
            let mut rgb = Vec::new();
            for band in source.chunks(stride * BLOCK).take(picture.rows) {
                let size = (width, BLOCK);
                unpack(band, size, stride, (bytes, first_high), masks, &mut rgb);
                picture.add(&rgb, width * RGB.bytes, RGB);
            }
            picture
        }
    }
}

enum Image<'a> {
    Shared(&'a [u8]),
    Owned(Vec<u8>),
}

fn unpack(
    source: &[u8],
    (width, height): (usize, usize),
    stride: usize,
    (bytes, first_high): (usize, bool),
    masks: [u32; 3],
    rgb: &mut Vec<u8>,
) {
    let scales = masks.map(|mask| (mask.trailing_zeros(), mask >> mask.trailing_zeros()));
    rgb.clear();
    rgb.resize(width * height * 3, 0);
    for (target, row) in rgb
        .chunks_exact_mut(width * 3)
        .zip(source.chunks(stride.max(1)))
    {
        for (to, from) in target
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(row.chunks_exact(bytes))
        {
            let value = if first_high {
                from.iter()
                    .fold(0u32, |value, byte| value << 8 | u32::from(*byte))
            } else {
                from.iter()
                    .rev()
                    .fold(0u32, |value, byte| value << 8 | u32::from(*byte))
            };
            for ((channel, mask), (shift, most)) in to.iter_mut().zip(masks).zip(scales) {
                let level = (value & mask) >> shift;
                *channel =
                    u8::try_from(u64::from(level) * 255 / u64::from(most)).unwrap_or(u8::MAX);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::tests::{noise, pixel_by_pixel};

    #[test]
    fn colours_that_are_not_whole_bytes_keep_their_block_means() {
        for (bytes, masks) in [
            (2_usize, [0xF800, 0x07E0, 0x001F]),
            (2, [0x7C00, 0x03E0, 0x001F]),
            (4, [0x3FF0_0000, 0x000F_FC00, 0x0000_03FF]),
        ] {
            for first_high in [false, true] {
                let (width, height) = (333, 77);
                let stride = (width * bytes).next_multiple_of(4);
                let source = noise(stride * (height - 1) + width * bytes, 0x9E37_79B9);
                let expected = pixel_by_pixel((width, height), |x, y| {
                    let at = y * stride + x * bytes;
                    let mut pixel = source[at..at + bytes].to_vec();
                    if first_high {
                        pixel.reverse();
                    }
                    pixel.resize(4, 0);
                    let value = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
                    masks.map(|mask: u32| {
                        let shift = mask.trailing_zeros();
                        (((value & mask) >> shift) * 255 / (mask >> shift)) as u8
                    })
                });
                let pixels = Pixels::Masks {
                    bytes,
                    first_high,
                    masks,
                };
                assert!(read(&source, (width, height), stride, pixels) == expected);
            }
        }
    }
}
