use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::tr;
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::{
    ElementState, KeyEvent, MouseScrollDelta, TouchPhase, WindowEvent,
};
use slint::winit_030::winit::keyboard::{Key, KeyLocation, ModifiersState, NamedKey};
use slint::winit_030::winit::platform::modifier_supplement::KeyEventExtModifierSupplement as _;
use slint::winit_030::{EventResult, WinitWindowAccessor as _};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Quit,
    CloseWindow,
    Help,
    Settings,
    ZoomIn,
    ZoomOut,
    ActualSize,
}

impl Action {
    pub const ALL: [Self; 7] = [
        Self::Quit,
        Self::CloseWindow,
        Self::Help,
        Self::Settings,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ActualSize,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Quit => "quit",
            Self::CloseWindow => "close-window",
            Self::Help => "help",
            Self::Settings => "settings",
            Self::ZoomIn => "zoom-in",
            Self::ZoomOut => "zoom-out",
            Self::ActualSize => "actual-size",
        }
    }

    pub fn of_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    pub fn name(self) -> String {
        match self {
            // i18n: a keyboard shortcut's action: end Coldplate's window, also when it stays in the tray
            Self::Quit => tr("Quit"),
            // i18n: a keyboard shortcut's action, like the window's close button
            Self::CloseWindow => tr("Close Window"),
            // i18n: a keyboard shortcut's action: open the Help page
            Self::Help => tr("Help"),
            // i18n: a keyboard shortcut's action: open the Settings page
            Self::Settings => tr("Settings"),
            // i18n: a keyboard shortcut's action: make everything in the window larger
            Self::ZoomIn => tr("Zoom In"),
            // i18n: a keyboard shortcut's action: make everything in the window smaller
            Self::ZoomOut => tr("Zoom Out"),
            // i18n: a keyboard shortcut's action: zoom back to 100 %
            Self::ActualSize => tr("Actual Size"),
        }
    }

    pub fn defaults(self) -> &'static [&'static str] {
        match self {
            Self::Quit => &["ctrl+q"],
            Self::CloseWindow => &["ctrl+w"],
            Self::Help => &["f1"],
            Self::Settings => &["ctrl+shift+,"],
            Self::ZoomIn => &["ctrl++", "ctrl+=", "ctrl+shift+="],
            Self::ZoomOut => &["ctrl+-"],
            Self::ActualSize => &["ctrl+0"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    ctrl: bool,
    shift: bool,
    alt: bool,
    key: String,
}

impl Binding {
    pub fn parse(text: &str) -> Option<Self> {
        let mut binding = Self {
            ctrl: false,
            shift: false,
            alt: false,
            key: String::new(),
        };
        let mut rest = text.trim();
        loop {
            if let Some(after) = rest.strip_prefix("ctrl+").filter(|after| !after.is_empty()) {
                binding.ctrl = true;
                rest = after;
            } else if let Some(after) = rest
                .strip_prefix("shift+")
                .filter(|after| !after.is_empty())
            {
                binding.shift = true;
                rest = after;
            } else if let Some(after) = rest.strip_prefix("alt+").filter(|after| !after.is_empty())
            {
                binding.alt = true;
                rest = after;
            } else {
                break;
            }
        }
        binding.key = rest.to_string();
        binding.usable().then_some(binding)
    }

    fn usable(&self) -> bool {
        let function_key = self.key.len() > 1 && self.key.starts_with('f');
        !self.key.is_empty() && (self.ctrl || self.alt || function_key)
    }

    pub fn stored(&self) -> String {
        let mut text = String::new();
        for (on, word) in [
            (self.ctrl, "ctrl+"),
            (self.shift, "shift+"),
            (self.alt, "alt+"),
        ] {
            if on {
                text.push_str(word);
            }
        }
        text.push_str(&self.key);
        text
    }

    pub fn shown(&self) -> String {
        let mut words = Vec::new();
        if self.ctrl {
            // i18n: the Ctrl key, as written on keyboards in this language
            words.push(tr("Ctrl"));
        }
        if self.shift {
            // i18n: the Shift key, as written in this language
            words.push(tr("Shift"));
        }
        if self.alt {
            // i18n: the Alt key, as written in this language
            words.push(tr("Alt"));
        }
        words.push(self.key.to_uppercase());
        words.join("+")
    }
}

pub fn bindings(action: Action, chosen: &BTreeMap<String, Vec<String>>) -> Vec<Binding> {
    match chosen.get(action.id()) {
        Some(texts) => texts
            .iter()
            .filter_map(|text| Binding::parse(text))
            .collect(),
        None => action
            .defaults()
            .iter()
            .filter_map(|text| Binding::parse(text))
            .collect(),
    }
}

pub enum Heard {
    Action(Action),
    Captured(Option<Binding>),
    Zoom(i32),
    Focus(bool),
}

type Observer = Box<dyn Fn(&WindowEvent)>;

thread_local! {
    static TABLE: RefCell<Vec<(Binding, Action)>> = const { RefCell::new(Vec::new()) };
    static CAPTURING: Cell<bool> = const { Cell::new(false) };
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
    static LAST_INPUT: Cell<Option<Instant>> = const { Cell::new(None) };
    static FOCUSED: Cell<bool> = const { Cell::new(false) };
}

fn note_input(event: &WindowEvent) {
    match event {
        WindowEvent::Focused(on) => {
            FOCUSED.set(*on);
            LAST_INPUT.set(Some(Instant::now()));
        }
        WindowEvent::KeyboardInput { .. }
        | WindowEvent::MouseInput { .. }
        | WindowEvent::MouseWheel { .. }
        | WindowEvent::Touch(_)
        | WindowEvent::CursorMoved { .. } => LAST_INPUT.set(Some(Instant::now())),
        _ => {}
    }
}

pub fn idle_for() -> Option<Duration> {
    FOCUSED
        .get()
        .then(|| LAST_INPUT.get().map_or(Duration::ZERO, |at| at.elapsed()))
}

pub fn observe(observer: impl Fn(&WindowEvent) + 'static) {
    OBSERVER.with(|slot| *slot.borrow_mut() = Some(Box::new(observer)));
}

pub fn set_table(chosen: &BTreeMap<String, Vec<String>>) {
    let table = Action::ALL
        .into_iter()
        .flat_map(|action| {
            bindings(action, chosen)
                .into_iter()
                .map(move |binding| (binding, action))
        })
        .collect();
    TABLE.with(|slot| *slot.borrow_mut() = table);
}

pub fn capture(on: bool) {
    CAPTURING.with(|capturing| capturing.set(on));
}

pub fn set_scale(scale: f32) {
    SCALE.with(|slot| slot.set(scale));
}

pub fn system_scale_before_hiding(window: &slint::Window) {
    let Some(system) = window.with_winit_window(|winit| winit.scale_factor() as f32) else {
        return;
    };
    let size = window.size();
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: system,
    });
    if size.width > 0 && size.height > 0 {
        window.dispatch_event(slint::platform::WindowEvent::Resized {
            size: size.to_logical(system),
        });
    }
}

fn pressed(event: &KeyEvent, modifiers: ModifiersState) -> Option<Binding> {
    let key = if event.location == KeyLocation::Numpad {
        event.logical_key.clone()
    } else {
        event.key_without_modifiers()
    };
    let key = match key {
        Key::Character(text) => text.to_lowercase(),
        Key::Named(named) => {
            let number = [
                NamedKey::F1,
                NamedKey::F2,
                NamedKey::F3,
                NamedKey::F4,
                NamedKey::F5,
                NamedKey::F6,
                NamedKey::F7,
                NamedKey::F8,
                NamedKey::F9,
                NamedKey::F10,
                NamedKey::F11,
                NamedKey::F12,
            ]
            .iter()
            .position(|key| *key == named)?;
            format!("f{}", number + 1)
        }
        _ => return None,
    };
    Some(Binding {
        ctrl: modifiers.control_key(),
        shift: modifiers.shift_key(),
        alt: modifiers.alt_key(),
        key,
    })
}

fn heard_key(event: &KeyEvent, modifiers: ModifiersState) -> Option<Heard> {
    if event.state != ElementState::Pressed {
        return None;
    }
    if CAPTURING.with(Cell::get) {
        if event.logical_key == Key::Named(NamedKey::Escape) {
            return Some(Heard::Captured(None));
        }
        let binding = pressed(event, modifiers).filter(Binding::usable)?;
        return Some(Heard::Captured(Some(binding)));
    }
    let binding = pressed(event, modifiers)?;
    TABLE.with(|table| {
        table
            .borrow()
            .iter()
            .find(|(known, _)| *known == binding)
            .map(|(_, action)| Heard::Action(*action))
    })
}

pub fn install(
    window: &slint::Window,
    landed: impl Fn(f32, f32) + 'static,
    heard: impl Fn(Heard) + 'static,
) {
    let modifiers = Cell::new(ModifiersState::empty());
    let wheel = Cell::new(0.0_f64);
    let pointer = Cell::new((0.0_f32, 0.0_f32));
    let press = Rc::new(Cell::new(None::<(f32, f32)>));
    let waiting = Rc::clone(&press);
    let land = Rc::new(move || {
        if let Some((x, y)) = waiting.take() {
            landed(x, y);
        }
    });
    let soon = Rc::clone(&land);
    let pressed = move |place| {
        press.set(Some(place));
        let land = Rc::clone(&soon);
        slint::Timer::single_shot(Duration::ZERO, move || land());
    };
    window.on_winit_window_event(move |window, event| {
        land();
        OBSERVER.with(|slot| {
            if let Some(observer) = slot.borrow().as_ref() {
                observer(event);
            }
        });
        crate::taskbar::heard(window, event);
        crate::placement::heard(window, event);
        crate::clipboard::heard(window);
        note_input(event);
        let wanted = SCALE.with(Cell::get);
        let system = window
            .with_winit_window(|winit| winit.scale_factor() as f32)
            .unwrap_or(1.0);
        if (window.scale_factor() - system * wanted).abs() > 0.001 {
            let size = window.size();
            window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: system * wanted,
            });
            if size.width > 0 && size.height > 0 {
                window.dispatch_event(slint::platform::WindowEvent::Resized {
                    size: size.to_logical(system * wanted),
                });
            }
        }
        match event {
            WindowEvent::Focused(on) => {
                heard(Heard::Focus(*on));
                EventResult::Propagate
            }
            WindowEvent::ModifiersChanged(now) => {
                modifiers.set(now.state());
                EventResult::Propagate
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: *scale_factor as f32 * wanted,
                });
                EventResult::PreventDefault
            }
            WindowEvent::KeyboardInput { event, .. } => match heard_key(event, modifiers.get()) {
                Some(found) => {
                    heard(found);
                    EventResult::PreventDefault
                }
                None => EventResult::Propagate,
            },
            WindowEvent::MouseWheel { delta, .. } if modifiers.get().control_key() => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(*y),
                    MouseScrollDelta::PixelDelta(position) => position.y / 40.0,
                };
                let total = wheel.get() + lines;
                let steps = total.trunc();
                wheel.set(total - steps);
                if steps != 0.0 {
                    heard(Heard::Zoom(steps as i32));
                }
                EventResult::PreventDefault
            }
            WindowEvent::CursorMoved { position, .. } => {
                pointer.set(logical(position, window.scale_factor()));
                EventResult::Propagate
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } => {
                pressed(pointer.get());
                EventResult::Propagate
            }
            WindowEvent::Touch(touch) if touch.phase == TouchPhase::Started => {
                pressed(logical(&touch.location, window.scale_factor()));
                EventResult::Propagate
            }
            _ => EventResult::Propagate,
        }
    });
}

fn logical(position: &PhysicalPosition<f64>, scale: f32) -> (f32, f32) {
    (position.x as f32 / scale, position.y as f32 / scale)
}
