use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use coldplate_ipc::{
    Edge, Event, ScreenArea,
    i18n::{tr, trf},
};
use coldplate_proto::octo::{Effect, LedController, STRIP_LEDS, screen_packet};

use super::{Outcome, Port, Session};

const PERIOD: Duration = Duration::from_millis(32);
type Rgb = [u8; 3];

struct Grid {
    rows: usize,
    columns: usize,
    pixels: Vec<Rgb>,
    crop: [usize; 2],
}

impl Grid {
    fn reduce(width: usize, height: usize, rgb: &[u8]) -> Option<Self> {
        if !(8..=16384).contains(&width)
            || !(8..=16384).contains(&height)
            || width * height * 3 != rgb.len()
        {
            return None;
        }
        let (columns, rows) = (width / 8, height / 8);
        let mut pixels = Vec::with_capacity(columns * rows);
        let mut sums = vec![[0u16; 3]; columns];
        for band in rgb.chunks_exact(width * 24) {
            sums.fill([0; 3]);
            for line in band.chunks_exact(width * 3) {
                for (block, sum) in line.as_chunks::<24>().0.iter().zip(&mut sums) {
                    for p in block.as_chunks::<3>().0 {
                        sum[0] += u16::from(p[0]);
                        sum[1] += u16::from(p[1]);
                        sum[2] += u16::from(p[2]);
                    }
                }
            }
            pixels.extend(sums.iter().map(|c| c.map(|v| (v / 64) as u8)));
        }
        let mut grid = Self {
            rows,
            columns,
            pixels,
            crop: [0; 2],
        };
        grid.crop = [grid.bar(true, columns / 3), grid.bar(false, rows / 5)];
        Some(grid)
    }

    fn bar(&self, vertical: bool, limit: usize) -> usize {
        let across = if vertical { self.rows } else { self.columns };
        (0..=limit)
            .find(|&n| {
                (0..across).any(|i| {
                    let index = if vertical {
                        i * self.columns + n
                    } else {
                        n * self.columns + i
                    };
                    self.pixels[index].iter().any(|&value| value > 32)
                })
            })
            .unwrap_or(0)
            .saturating_sub(2)
    }

    fn sample(&self, area: ScreenArea, count: usize, led: usize) -> Rgb {
        let [x, y] = self.crop;
        let (width, height) = (self.columns - 2 * x, self.rows - 2 * y);
        let (along, across) = match area.edge {
            Edge::Top | Edge::Bottom => (width, height),
            Edge::Left | Edge::Right => (height, width),
        };
        let depth = (across * usize::from(area.depth) / 1000).max(1);
        let span = along * usize::from(area.end - area.start);
        let size = ((span + 500 * count) / (1000 * count)).max(1);
        let centre = along * usize::from(area.start + area.end) / 1000;
        let index = if area.reverse { count - led - 1 } else { led };
        let start =
            (centre as isize - (count * size) as isize).div_euclid(2) + (size * index) as isize;
        let mut sums = [0u32; 3];
        let mut n = 0;
        for a in start..start + size as isize {
            let pos = a.clamp(0, along as isize - 1) as usize;
            for d in 0..depth {
                let (column, row) = match area.edge {
                    Edge::Top => (pos, d),
                    Edge::Bottom => (pos, height - 1 - d),
                    Edge::Left => (d, pos),
                    Edge::Right => (width - 1 - d, pos),
                };
                let pixel = self.pixels[(y + row) * self.columns + x + column];
                if pixel != [0; 3] {
                    for (sum, value) in sums.iter_mut().zip(pixel) {
                        *sum += u32::from(value);
                    }
                    n += 1;
                }
            }
        }
        corrected(sums.map(|sum| (sum / n.max(1)) as u8), area.brightness)
    }
}

fn interpolate(table: &[(u16, Rgb)], value: u16, channel: usize) -> f32 {
    let step = table
        .partition_point(|&(v, _)| v < value)
        .clamp(1, table.len() - 1);
    let (lo, a) = table[step - 1];
    let (hi, b) = table[step];
    let fraction = f32::from(value - lo) / f32::from(hi - lo);
    f32::from(a[channel]) + fraction * f32::from(b[channel] - a[channel])
}

fn corrected(pixel: Rgb, brightness: u16) -> Rgb {
    const GREY: &[(u16, Rgb)] = &[
        (0, [0; 3]),
        (4, [0; 3]),
        (8, [2, 2, 1]),
        (16, [6, 6, 4]),
        (24, [11, 10, 8]),
        (32, [18, 16, 12]),
        (48, [33, 29, 23]),
        (64, [53, 45, 35]),
        (80, [76, 65, 48]),
        (96, [95, 81, 60]),
        (112, [111, 95, 70]),
        (128, [127, 108, 80]),
        (144, [143, 122, 90]),
        (160, [159, 135, 100]),
        (176, [175, 149, 110]),
        (192, [191, 163, 120]),
        (208, [207, 176, 130]),
        (224, [223, 190, 141]),
        (240, [239, 204, 151]),
        (255, [254, 216, 160]),
    ];
    const WHITE: &[(u16, Rgb)] = &[
        (0, [0; 3]),
        (100, [8, 7, 6]),
        (250, [23, 21, 19]),
        (500, [58, 54, 46]),
        (750, [120, 108, 88]),
        (1000, [254, 216, 160]),
    ];
    let [r, g, b] = pixel.map(f32::from);
    let least = r.min(g).min(b);
    let most = r.max(g).max(b);
    std::array::from_fn(|i| {
        let value = f32::from(pixel[i]);
        let level = interpolate(GREY, u16::from(pixel[i]), i);
        let white = interpolate(WHITE, brightness, i);
        let peak = [254., 216., 160.][i];
        let primary = [22., -7., 41.][i];
        let secondary = [9., if b > r { 2. } else { 0. }, 0.][i];
        let lift = primary + (secondary - primary) * ((most - value) / 127.).min(1.);
        let extra = lift * (value - least) * (255. - value) / (128. * 127.);
        ((level + extra).clamp(0., peak) * white / peak).round() as u8
    })
}

#[derive(Default)]
struct Capture {
    stop: AtomicBool,
    latest: Mutex<Option<Arc<Grid>>>,
    error: Mutex<Option<String>>,
}

#[derive(Default)]
pub(super) struct Screen {
    pub(super) sharing: bool,
    problem: Option<String>,
    worker: Option<Arc<Capture>>,
    next: Option<Instant>,
    previous: Option<Arc<Grid>>,
    samples: [Vec<Rgb>; LedController::COUNT],
    colours: [Vec<[f32; 3]>; LedController::COUNT],
}

impl Drop for Screen {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.stop.store(true, Ordering::Release);
        }
    }
}

impl Screen {
    fn start(&mut self) -> Result<(), String> {
        let worker = Arc::new(Capture::default());
        let input = Arc::clone(&worker);
        crate::threads::spawn("coldplate-screen", move || {
            let result = crate::capture::run(&input.stop, |w, h, rgb| {
                let Some(grid) = Grid::reduce(w, h, rgb) else {
                    *input.error.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(tr("Coldplate could not read the shared screen image."));
                    input.stop.store(true, Ordering::Release);
                    return;
                };
                *input.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(grid));
            });
            if !input.stop.load(Ordering::Acquire) {
                *input.error.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(result.err().unwrap_or_else(|| tr("Screen sharing ended.")));
            }
        })
        .map_err(|e| e.to_string())?;
        self.worker = Some(worker);
        Ok(())
    }
}

impl Session {
    fn screen_areas(&self) -> Vec<ScreenArea> {
        let areas = self
            .device
            .as_ref()
            .and_then(|d| self.config.screen_areas.get(&d.info.serial));
        LedController::all()
            .map(|led| {
                areas
                    .and_then(|values| values.get(&(led.number() as u8)))
                    .copied()
                    .unwrap_or_default()
            })
            .collect()
    }

    pub(super) fn screen_event(&self) -> Event {
        Event::ScreenLighting {
            areas: self.screen_areas(),
            sharing: self.screen.sharing,
            problem: self.screen.problem.clone(),
        }
    }

    pub(super) fn set_screen_area(&mut self, led: u8, area: ScreenArea) -> Outcome {
        let Some(device) = &self.device else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        if LedController::from_number(usize::from(led)).is_none() || !area.valid() {
            return Outcome::failed(tr(
                "Check the LED controller, screen range, depth and brightness.",
            ));
        }
        let mut changed = self.config.clone();
        let areas = changed
            .screen_areas
            .entry(device.info.serial.clone())
            .or_default();
        if area == ScreenArea::default() {
            areas.remove(&led);
        } else {
            areas.insert(led, area);
        }
        if areas.is_empty() {
            changed.screen_areas.remove(&device.info.serial);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.screen.previous = None;
        Outcome::done(vec![self.screen_event()])
    }

    fn screen_count(&self, led: LedController) -> Option<usize> {
        let record = self.device.as_ref()?.settings.led_record(led);
        (record.known_effect() == Some(Effect::Ambient)
            && record.led_count > 0
            && i32::from(record.first_led) + i32::from(record.led_count) <= STRIP_LEDS)
            .then_some(usize::from(record.led_count))
    }

    fn can_share(&self) -> bool {
        !self.config.service.safe_mode
            && !self.standing_by
            && !self.asleep
            && LedController::all().any(|led| self.screen_count(led).is_some())
    }

    pub(super) fn share_screen(&mut self, on: bool) -> Outcome {
        if on && !self.can_share() {
            return Outcome::failed(tr(
                "Screen sharing needs an OCTO with AMBIENTpx and the service running outside safe mode.",
            ));
        }
        if !on {
            self.screen = Screen::default();
        }
        self.screen.sharing = on;
        self.screen.problem = None;
        Outcome::done(vec![self.screen_event()])
    }

    pub(crate) fn screen_due(&self) -> Option<Instant> {
        self.screen
            .sharing
            .then(|| self.screen.next.unwrap_or_else(Instant::now))
    }

    pub(super) fn stop_unused_screen(&mut self) -> Option<Event> {
        if self.screen.sharing && !self.can_share() {
            self.screen = Screen::default();
            return Some(self.screen_event());
        }
        None
    }

    pub(crate) fn send_screen(&mut self, port: &mut dyn Port, now: Instant) -> Option<Event> {
        if !self.screen.sharing {
            return None;
        }
        if let Some(event) = self.stop_unused_screen() {
            return Some(event);
        }
        if self.screen.next.is_some_and(|next| now < next) {
            return None;
        }
        self.screen.next = Some(now + PERIOD);
        if let Err(message) = self.stream_screen(port, now) {
            self.note(&message);
            self.screen = Screen::default();
            self.screen.problem = Some(message);
            return Some(self.screen_event());
        }
        None
    }

    fn stream_screen(&mut self, port: &mut dyn Port, now: Instant) -> Result<(), String> {
        if self.screen.worker.is_none() {
            self.screen.start()?;
        }
        let Some(input) = &self.screen.worker else {
            return Ok(());
        };
        if let Some(message) = input
            .error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            return Err(message);
        }
        let frame = input
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(frame) = frame else {
            return Ok(());
        };
        let fresh = self
            .screen
            .previous
            .as_ref()
            .is_none_or(|before| !Arc::ptr_eq(before, &frame));
        for (led, area) in LedController::all().zip(self.screen_areas()) {
            let Some(count) = self.screen_count(led) else {
                self.screen.colours[led.index()].clear();
                continue;
            };
            let colours = &mut self.screen.colours[led.index()];
            let samples = &mut self.screen.samples[led.index()];
            let opening = colours.is_empty();
            if fresh || colours.len() != count {
                colours.resize(count, [0.; 3]);
                samples.clear();
                samples.extend((0..count).map(|index| frame.sample(area, count, index)));
            }
            if !opening {
                for (colour, &sample) in colours.iter_mut().zip(samples.iter()) {
                    for (value, to) in colour.iter_mut().zip(sample) {
                        let target = f32::from(to);
                        let rate = if sample == [0; 3] {
                            1.
                        } else if target > *value {
                            1. / 3.
                        } else if to == 0 {
                            0.2
                        } else {
                            0.3
                        };
                        *value += rate * (target - *value);
                    }
                }
            }
            let mut pixels = [[0u8; 3]; 90];
            for (pixel, c) in pixels.iter_mut().zip(colours) {
                *pixel = c.map(|v| v.round() as u8);
            }
            let Some(packet) = screen_packet(led, &pixels[..count]) else {
                continue;
            };
            let remaining = PERIOD.saturating_sub(now.elapsed());
            if remaining.as_millis() == 0 {
                self.screen.previous = None;
                return Ok(());
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "screen colours, streamed while sharing runs"
            )]
            port.send_screen(&packet, remaining).map_err(|error| {
                // i18n: {0} is the USB error
                trf(
                    "Screen sharing stopped because the OCTO did not accept the colours. {0}",
                    &[&error],
                )
            })?;
        }
        self.screen.previous = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
impl Screen {
    pub(super) fn frame(&mut self, width: usize, height: usize, rgb: &[u8]) {
        let input = self.worker.get_or_insert_with(Default::default);
        *input.latest.lock().unwrap() = Some(Arc::new(Grid::reduce(width, height, rgb).unwrap()));
    }
}
