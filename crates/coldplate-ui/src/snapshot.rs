use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::time::{Duration, Instant};

use coldplate_views::{App, AppWindow};
use slint::{ComponentHandle, Model};

const LOOK: Duration = Duration::from_millis(100);
const LOOKS_ALIKE: u8 = 3;
const PATIENCE: Duration = Duration::from_secs(5);
const READ_PATIENCE: Duration = Duration::from_secs(15);
const MOST: u16 = 4096;

#[derive(Clone, Copy)]
pub struct Size {
    pub width: u16,
    pub height: u16,
}

pub fn size(text: &str) -> Result<Size, String> {
    let (width, height) = text
        .split_once('x')
        .ok_or("give it as WIDTHxHEIGHT, such as 1600x1000")?;
    let within = |part: &str, least: u16| {
        part.parse::<u16>()
            .ok()
            .filter(|value| (least..=MOST).contains(value))
    };
    match (within(width, 1024), within(height, 600)) {
        (Some(width), Some(height)) => Ok(Size { width, height }),
        _ => Err(format!("give whole pixels from 1024x600 to {MOST}x{MOST}")),
    }
}

pub fn when_demo_loaded(
    weak: slint::Weak<AppWindow>,
    deadline: Instant,
    then: impl FnOnce(bool) + 'static,
) {
    let ready = weak.upgrade().is_some_and(|window| {
        let app = window.global::<App>();
        app.get_service_connected() && app.get_other_devices().row_count() > 0
    });
    if ready || Instant::now() >= deadline {
        then(ready);
    } else {
        slint::Timer::single_shot(Duration::from_millis(100), move || {
            when_demo_loaded(weak, deadline, then);
        });
    }
}

pub type Picture = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

fn settled(alike: u8, reading: bool, elapsed: Duration) -> bool {
    if reading {
        elapsed >= READ_PATIENCE
    } else {
        alike >= LOOKS_ALIKE || elapsed >= PATIENCE
    }
}

pub fn when_settled(
    weak: slint::Weak<AppWindow>,
    waiting: impl Fn() -> bool + 'static,
    save: impl FnOnce(Result<Picture, String>) + 'static,
) {
    look_until_settled(weak, Instant::now(), None, waiting, save);
}

fn look_until_settled(
    weak: slint::Weak<AppWindow>,
    started: Instant,
    seen: Option<(Picture, u8)>,
    waiting: impl Fn() -> bool + 'static,
    save: impl FnOnce(Result<Picture, String>) + 'static,
) {
    let Some(window) = weak.upgrade() else {
        return save(Err("the window is gone".to_owned()));
    };
    let picture = match window.window().take_snapshot() {
        Ok(picture) => picture,
        Err(error) => return save(Err(error.to_string())),
    };
    let reading = waiting() || window.global::<App>().get_aquaero_setup().reading;
    let alike = match seen {
        Some((last, alike)) if !reading && last.as_bytes() == picture.as_bytes() => alike + 1,
        _ => 1,
    };
    if settled(alike, reading, started.elapsed()) {
        save(Ok(picture));
    } else {
        slint::Timer::single_shot(LOOK, move || {
            look_until_settled(weak, started, Some((picture, alike)), waiting, save);
        });
    }
}

pub fn save(picture: &Picture, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        picture.width(),
        picture.height(),
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()?
        .write_image_data(picture.as_bytes())?;
    Ok(())
}
