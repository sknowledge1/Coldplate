use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use slint::winit_030::WinitWindowAccessor as _;
use slint::winit_030::winit::dpi::{self, LogicalSize};
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::monitor::MonitorHandle;
use slint::{ComponentHandle as _, PhysicalPosition, PhysicalSize, Window};

use crate::AppWindow;

const FITTED: f64 = 0.9;
const SETTLING: Duration = Duration::from_millis(300);
const PREFERRED_IN_APP_SLINT: (f64, f64) = (1600.0, 1000.0);

#[derive(Clone, Copy, PartialEq)]
enum Fitting {
    Done,
    Waiting,
    Unmaximising,
}

enum Step {
    Leave,
    Unmaximise,
    Fit(PhysicalSize),
}

thread_local! {
    static FITTING: Cell<Fitting> = const { Cell::new(Fitting::Done) };
    static SAVED: Cell<Option<PhysicalSize>> = const { Cell::new(None) };
    static FITTED_SIZE: Cell<Option<PhysicalSize>> = const { Cell::new(None) };
    static SHOWN: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Placement {
    width: u32,
    height: u32,
    #[serde(default)]
    maximised: bool,
    #[serde(default)]
    at: Option<(i32, i32)>,
}

fn file() -> Option<PathBuf> {
    Some(coldplate_ipc::folders::Folders::current()?.window)
}

fn has_position() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some()
}

pub fn restore(window: &Window) {
    let Some(placement) = file()
        .and_then(|file| fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Placement>(&text).ok())
    else {
        return;
    };
    if placement.width > 0 && placement.height > 0 {
        let size = PhysicalSize::new(placement.width, placement.height);
        SAVED.set(Some(size));
        window.set_size(size);
    }
    if let Some((x, y)) = placement.at.filter(|_| has_position()) {
        window.set_position(PhysicalPosition::new(x, y));
    }
    if placement.maximised {
        window.set_maximized(true);
    }
}

pub fn remember(window: &Window) {
    if !window.is_visible() {
        return;
    }
    let size = window.size();
    let maximised = window.is_maximized();
    let previous = file()
        .and_then(|file| fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Placement>(&text).ok())
        .unwrap_or_default();
    let placement = if maximised {
        let fitted = FITTED_SIZE.get();
        Placement {
            width: fitted.map_or(previous.width, |size| size.width),
            height: fitted.map_or(previous.height, |size| size.height),
            maximised,
            ..previous
        }
    } else {
        let at = window.position();
        Placement {
            width: size.width,
            height: size.height,
            maximised,
            at: has_position().then_some((at.x, at.y)),
        }
    };
    let Some(file) = file().filter(|_| !crate::choice::held_back()) else {
        return;
    };
    if let Some(folder) = file.parent() {
        let _ = fs::create_dir_all(folder);
    }
    if let Ok(text) = serde_json::to_string(&placement) {
        let _ = fs::write(file, text);
    }
}

pub fn fit_to_screen(window: &AppWindow) {
    SHOWN.replace(Some(window.as_weak()));
    FITTING.set(Fitting::Waiting);
}

pub fn heard(window: &Window, event: &WindowEvent) {
    let settles = matches!(
        event,
        WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Moved(_)
            | WindowEvent::Focused(_)
    );
    if !settles || FITTING.get() == Fitting::Done {
        return;
    }
    let Some(step) = window.with_winit_window(next_step).flatten() else {
        return;
    };
    match step {
        Step::Leave => FITTING.set(Fitting::Done),
        Step::Unmaximise => {
            FITTING.set(Fitting::Unmaximising);
            window.set_maximized(false);
        }
        Step::Fit(size) => {
            FITTING.set(Fitting::Done);
            FITTED_SIZE.set(Some(size));
            window.set_size(size);
            let shown = SHOWN.take();
            // KWin keeps the size it last saw drawn as the size to go back to.
            slint::Timer::single_shot(SETTLING, move || {
                if let Some(window) = shown.and_then(|shown| shown.upgrade()) {
                    window.window().set_maximized(true);
                }
            });
        }
    }
}

fn next_step(winit: &slint::winit_030::winit::window::Window) -> Option<Step> {
    if winit.fullscreen().is_some() {
        return Some(Step::Leave);
    }
    let monitor = screen(winit)?;
    let room = monitor.size().to_logical::<f64>(monitor.scale_factor());
    let scale = winit.scale_factor();
    let too_big = |size: LogicalSize<f64>| size.width > room.width || size.height > room.height;
    if winit.is_maximized() {
        if FITTING.get() == Fitting::Unmaximising {
            return None;
        }
        let wanted = SAVED.get().map_or(
            LogicalSize::new(PREFERRED_IN_APP_SLINT.0, PREFERRED_IN_APP_SLINT.1),
            |size| dpi::PhysicalSize::new(size.width, size.height).to_logical(scale),
        );
        return Some(if too_big(wanted) {
            Step::Unmaximise
        } else {
            Step::Leave
        });
    }
    let size = winit.outer_size().to_logical::<f64>(scale);
    if FITTING.get() != Fitting::Unmaximising && !too_big(size) {
        return Some(Step::Leave);
    }
    let fitted =
        LogicalSize::new(room.width * FITTED, room.height * FITTED).to_physical::<u32>(scale);
    Some(Step::Fit(PhysicalSize::new(fitted.width, fitted.height)))
}

fn screen(winit: &slint::winit_030::winit::window::Window) -> Option<MonitorHandle> {
    if let Some(monitor) = winit.current_monitor().or_else(|| winit.primary_monitor()) {
        return Some(monitor);
    }
    let mut all = winit.available_monitors();
    let only = all.next();
    all.next().is_none().then_some(only).flatten()
}
