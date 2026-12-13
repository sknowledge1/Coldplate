use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};

mod pipewire;
mod portal;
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

struct Picture {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

pub(crate) fn run(
    stop: &AtomicBool,
    mut publish: impl FnMut(usize, usize, &[u8]),
) -> Result<(), String> {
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

fn shared(stop: &AtomicBool, publish: &mut impl FnMut(usize, usize, &[u8])) -> Result<(), String> {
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
        match stream.next(TICK)? {
            Some(_) if stop.load(Ordering::Relaxed) => break,
            Some(picture) => {
                let start = Instant::now();
                seen = true;
                publish(picture.width, picture.height, &picture.rgb);
                stream.give_back(picture);
                std::thread::sleep(PACE.saturating_sub(start.elapsed()));
            }
            None if !seen && started.elapsed() > FIRST_PICTURE => {
                // i18n: why the screen cannot be captured
                return Err(tr("the desktop sent no picture of the screen"));
            }
            None => {}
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

fn pack(
    source: &[u8],
    (width, height): (usize, usize),
    stride: usize,
    layout: Layout,
    rgb: &mut Vec<u8>,
) {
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
            .zip(row.chunks_exact(layout.bytes))
        {
            *to = [from[layout.red], from[layout.green], from[layout.blue]];
        }
    }
}
