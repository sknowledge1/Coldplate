use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};

mod pipewire;
mod portal;
#[cfg(test)]
mod tests;
mod x11;

const LONGEST_SIDE: usize = 16_384;
const MOST_PIXELS: usize = 7680 * 4320;
const PACE: Duration = Duration::from_millis(30);
const TICK: Duration = Duration::from_millis(50);
const FIRST_PICTURE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    bytes: usize,
    red: usize,
    green: usize,
    blue: usize,
}

const BLOCK: usize = 8;
const RGB: Layout = Layout {
    bytes: 3,
    red: 0,
    green: 1,
    blue: 2,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) columns: usize,
    pub(crate) rows: usize,
    pub(crate) blocks: Vec<[u8; 3]>,
}

impl Picture {
    fn empty((width, height): (usize, usize)) -> Self {
        let (columns, rows) = (width / BLOCK, height / BLOCK);
        Self {
            columns,
            rows,
            blocks: Vec::with_capacity(columns * rows),
        }
    }

    fn read(source: &[u8], size: (usize, usize), stride: usize, layout: Layout) -> Self {
        let mut picture = Self::empty(size);
        picture.add(source, stride, layout);
        picture
    }

    fn add(&mut self, source: &[u8], stride: usize, layout: Layout) {
        if layout.bytes == 3 {
            self.average::<3>(source, stride, layout);
        } else {
            self.average::<4>(source, stride, layout);
        }
    }

    fn average<const BYTES: usize>(&mut self, source: &[u8], stride: usize, layout: Layout) {
        let used = self.columns * BLOCK * BYTES;
        let mut sums = vec![0u16; used];
        for band in source.chunks(stride * BLOCK).take(self.rows) {
            let lines: [_; BLOCK] = std::array::from_fn(|line| &band[line * stride..][..used]);
            for (at, sum) in sums.iter_mut().enumerate() {
                *sum = lines
                    .iter()
                    .fold(0, |sum, line| sum.wrapping_add(u16::from(line[at])));
            }
            let blocks = sums.as_chunks::<BYTES>().0.as_chunks::<BLOCK>().0;
            self.blocks.extend(blocks.iter().map(|block| {
                let mut total = [0u16; BYTES];
                for pixel in block {
                    for (total, sum) in total.iter_mut().zip(pixel) {
                        *total = total.wrapping_add(*sum);
                    }
                }
                [layout.red, layout.green, layout.blue].map(|channel| (total[channel] / 64) as u8)
            }));
        }
    }

    #[cfg(test)]
    pub(crate) fn from_rgb(width: usize, height: usize, rgb: &[u8]) -> Self {
        Self::read(rgb, (width, height), width * 3, RGB)
    }
}

pub(crate) fn run(stop: &AtomicBool, mut publish: impl FnMut(Picture)) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    if x11_session() {
        x11::run(stop, &mut publish)
    } else {
        shared(stop, &mut publish)
    }
}

fn x11_session() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let wayland = std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland");
    !wayland && !set("WAYLAND_DISPLAY") && set("DISPLAY")
}

fn shared(stop: &AtomicBool, publish: &mut impl FnMut(Picture)) -> Result<(), String> {
    let api = pipewire::Api::load()?;
    let Some((mut cast, node, remote)) = portal::Cast::open(stop)? else {
        return Ok(());
    };
    let stream = pipewire::Stream::open(api, remote, node)?;
    let started = Instant::now();
    let mut seen = false;
    while !stop.load(Ordering::Relaxed) {
        if cast.ended() {
            return Err(ended());
        }
        if stream.ready(TICK)? {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let start = Instant::now();
            seen = true;
            if let Some(picture) = stream.take() {
                publish(picture);
            }
            std::thread::sleep(PACE.saturating_sub(start.elapsed()));
        } else if !seen && started.elapsed() > FIRST_PICTURE {
            // i18n: why the screen cannot be captured
            return Err(tr("the desktop sent no picture of the screen"));
        }
    }
    Ok(())
}

fn ended() -> String {
    // i18n: why the screen capture stopped
    tr("the desktop ended the screen sharing")
}

fn check_size(width: usize, height: usize) -> Result<(), String> {
    if width == 0 || height == 0 {
        // i18n: why the screen cannot be captured
        return Err(tr("the desktop sent an empty picture"));
    }
    if width > LONGEST_SIDE || height > LONGEST_SIDE || width * height > MOST_PIXELS {
        // i18n: why the screen cannot be captured; {0} and {1} are its width and height in pixels
        return Err(trf(
            "the screen is too large: {0} × {1} pixels",
            &[&width, &height],
        ));
    }
    Ok(())
}
