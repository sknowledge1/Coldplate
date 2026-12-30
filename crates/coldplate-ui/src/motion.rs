use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use coldplate_engine::motion::{BLINK, Beat, Pulse, TURN, blink_opacity, turn_degrees};
use coldplate_views::{AppWindow, Pages};
use slint::{ComponentHandle, Timer, TimerMode};

fn follow(beat: Beat, window: &AppWindow, beat_on: fn(&Pages<'_>)) -> impl Fn() -> u32 + use<> {
    let weak = window.as_weak();
    let started = Instant::now();
    let pulse = Rc::new(RefCell::new(Pulse::new(beat)));
    let timer = Timer::default();
    move || {
        if !timer.running() {
            let wait = pulse.borrow_mut().drawn(started.elapsed());
            let pulse = Rc::clone(&pulse);
            let weak = weak.clone();
            timer.start(TimerMode::SingleShot, wait, move || {
                pulse.borrow_mut().advance();
                if let Some(window) = weak.upgrade() {
                    beat_on(&window.global::<Pages>());
                }
            });
        }
        pulse.borrow().step()
    }
}

const GLIDE_PICTURE: Duration = Duration::from_millis(50);

fn eased(share: f32) -> f32 {
    if share < 0.5 {
        2.0 * share * share
    } else {
        1.0 - 2.0 * (1.0 - share) * (1.0 - share)
    }
}

fn install_glide(window: &AppWindow) {
    let pages = window.global::<Pages>();
    let started = Instant::now();
    let now = move || started.elapsed().as_millis() as i32;
    pages.on_glide_begins(now);
    let weak = window.as_weak();
    let timer = Timer::default();
    pages.on_glide_share(move |_, begun, time| {
        let passed = i64::from(now().wrapping_sub(begun));
        if passed < 0 || passed >= time {
            return 1.0;
        }
        if !timer.running() {
            let weak = weak.clone();
            timer.start(TimerMode::SingleShot, GLIDE_PICTURE, move || {
                if let Some(window) = weak.upgrade() {
                    let pages = window.global::<Pages>();
                    pages.set_glide_beats(pages.get_glide_beats().wrapping_add(1));
                }
            });
        }
        eased(passed as f32 / time as f32)
    });
}

fn until_the_next(seconds: bool) -> (i64, Duration) {
    let now = chrono::Utc::now().timestamp_millis();
    let unit = if seconds { 1_000 } else { 60_000 };
    let left = unit - now.rem_euclid(unit);
    (
        now.div_euclid(unit),
        Duration::from_millis(left.unsigned_abs() + 2),
    )
}

fn clock(window: &AppWindow, seconds: bool) -> impl Fn() + use<> {
    let weak = window.as_weak();
    let timer = Timer::default();
    let told = Rc::new(Cell::new(i64::MIN));
    move || {
        if timer.running() {
            return;
        }
        let (now, left) = until_the_next(seconds);
        let wait = if told.get() == now {
            left
        } else {
            Duration::ZERO
        };
        let weak = weak.clone();
        let told = Rc::clone(&told);
        timer.start(TimerMode::SingleShot, wait, move || {
            told.set(until_the_next(seconds).0);
            if let Some(window) = weak.upgrade() {
                let pages = window.global::<Pages>();
                pages.invoke_clock_ticked(seconds);
                if seconds {
                    pages.set_second_beats(pages.get_second_beats().wrapping_add(1));
                } else {
                    pages.set_minute_beats(pages.get_minute_beats().wrapping_add(1));
                }
            }
        });
    }
}

fn install_clocks(window: &AppWindow) {
    let by_second = clock(window, true);
    let by_minute = clock(window, false);
    window
        .global::<Pages>()
        .on_clock_words(move |words, seconds, _| {
            if seconds {
                by_second();
            } else {
                by_minute();
            }
            words
        });
}

pub fn install(window: &AppWindow) {
    install_glide(window);
    install_clocks(window);
    let pages = window.global::<Pages>();
    let shown = follow(BLINK, window, |pages| {
        pages.set_blink_beats(pages.get_blink_beats().wrapping_add(1));
    });
    pages.on_blink_opacity(move |_| blink_opacity(shown()));
    let shown = follow(TURN, window, |pages| {
        pages.set_turn_beats(pages.get_turn_beats().wrapping_add(1));
    });
    pages.on_turn_degrees(move |_| turn_degrees(shown()));
}
