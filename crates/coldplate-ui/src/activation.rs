use std::sync::{Mutex, PoisonError};

use slint::winit_030::winit::platform::startup_notify::WindowAttributesExtStartupNotify as _;
use slint::winit_030::winit::window::{ActivationToken, WindowAttributes};

static TOKEN: Mutex<Option<String>> = Mutex::new(None);

pub fn from_environment() -> Option<String> {
    let mut found = None;
    for key in ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"] {
        if let Ok(token) = std::env::var(key) {
            found = found.or(Some(token).filter(|token| !token.is_empty()));
            // SAFETY: called first thing in main, before any other thread starts.
            unsafe { std::env::remove_var(key) };
        }
    }
    found
}

pub fn keep(token: Option<String>) {
    *TOKEN.lock().unwrap_or_else(PoisonError::into_inner) = token;
}

pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    match TOKEN.lock().unwrap_or_else(PoisonError::into_inner).take() {
        Some(token) => attributes.with_activation_token(ActivationToken::from_raw(token)),
        None => attributes,
    }
}

pub fn on_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}
