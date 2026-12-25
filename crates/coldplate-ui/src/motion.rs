use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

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

pub fn install(window: &AppWindow) {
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
