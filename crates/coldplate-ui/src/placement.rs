use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use slint::{PhysicalPosition, PhysicalSize, Window};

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
    Some(
        crate::controller::base_folder("XDG_STATE_HOME", ".local/state")?
            .join("coldplate")
            .join("window.json"),
    )
}

// Wayland gives no window its position.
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
        window.set_size(PhysicalSize::new(placement.width, placement.height));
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
        Placement {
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
    let Some(file) = file() else {
        return;
    };
    if let Some(folder) = file.parent() {
        let _ = fs::create_dir_all(folder);
    }
    if let Ok(text) = serde_json::to_string(&placement) {
        let _ = fs::write(file, text);
    }
}
