use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use coldplate_engine::motion::{BLINK, Beat, Pulse, TURN, blink_opacity, turn_degrees};
use coldplate_views::{AppWindow, Pages};
use slint::{ComponentHandle, Timer, TimerMode};

fn follow(beat: Beat, window: &AppWindow, set: fn(&Pages<'_>, i32)) -> impl Fn(i32) -> u32 + use<> {
    let weak = window.as_weak();
    let started = Instant::now();
    let pulse = Rc::new(RefCell::new(Pulse::new(beat)));
    let timer = Timer::default();
    move |beats| {
        if !timer.running() {
            let wait = pulse.borrow_mut().drawn(started.elapsed());
            let pulse = Rc::clone(&pulse);
            let weak = weak.clone();
            timer.start(TimerMode::SingleShot, wait, move || {
                pulse.borrow_mut().advance();
                if let Some(window) = weak.upgrade() {
                    set(&window.global::<Pages>(), beats.wrapping_add(1));
                }
            });
        }
        pulse.borrow().step()
    }
}

pub fn install(window: &AppWindow) {
    let pages = window.global::<Pages>();
    let shown = follow(BLINK, window, |pages, beats| pages.set_blink_beats(beats));
    pages.on_blink_opacity(move |beats| blink_opacity(shown(beats)));
    let shown = follow(TURN, window, |pages, beats| pages.set_turn_beats(beats));
    pages.on_turn_degrees(move |beats| turn_degrees(shown(beats)));
}
