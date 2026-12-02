use coldplate_ipc::i18n::{tr, trf};
use slint::ComponentHandle as _;
use slint::winit_030::WinitWindowAccessor as _;

use super::Controller;
use super::props::{button_row, buttons_row, heading_row, note_row, value_row};
use crate::PropRow;
use crate::shortcuts::{self, Action, Binding};

pub(super) const NOTICE_ZOOM: i32 = 2;
const ZOOM_STEP: u32 = 10;
const LEAST_ZOOM: u32 = 50;
const MOST_ZOOM: u32 = 300;
// The window's minimum size in app.slint.
const SMALLEST_WINDOW: (f64, f64) = (1100.0, 700.0);

impl Controller {
    pub fn start_keys(&mut self) {
        shortcuts::set_table(&self.play.ui.shortcuts);
        self.apply_zoom();
    }

    // Coldplate's sizes were drawn for 12 px text; a point is 4/3 px.
    pub fn text_points(&mut self, points: f32) {
        self.text_scale = (points * 4.0 / 3.0 / 12.0).clamp(0.5, 3.0);
        self.apply_zoom();
    }

    pub fn show_zoom_once(&mut self, zoom: u32) {
        self.play.ui.zoom = zoom;
    }

    // Zooming keeps the window's size, so it goes only as far as the window holds the layout.
    fn zoom_room(&self) -> u32 {
        let Some(window) = self.window.upgrade() else {
            return MOST_ZOOM;
        };
        let size = window.window().size();
        let system = window
            .window()
            .with_winit_window(|winit| winit.scale_factor())
            .unwrap_or(1.0)
            * f64::from(self.text_scale);
        if size.width == 0 || size.height == 0 {
            return MOST_ZOOM;
        }
        let across = f64::from(size.width) / (SMALLEST_WINDOW.0 * system);
        let down = f64::from(size.height) / (SMALLEST_WINDOW.1 * system);
        ((across.min(down) * 100.0) as u32 / ZOOM_STEP * ZOOM_STEP).clamp(100, MOST_ZOOM)
    }

    fn apply_zoom(&mut self) {
        let zoom = self.play.ui.zoom.clamp(LEAST_ZOOM, MOST_ZOOM);
        let scale = zoom as f32 / 100.0 * self.text_scale;
        shortcuts::set_scale(scale);
        if let Some(window) = self.window.upgrade() {
            let system = window
                .window()
                .with_winit_window(|winit| winit.scale_factor() as f32);
            if let Some(system) = system {
                let size = window.window().size();
                window
                    .window()
                    .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                        scale_factor: system * scale,
                    });
                // Without this, Slint keeps the logical size and the window grows or shrinks.
                if window.window().is_visible() && size.width > 0 && size.height > 0 {
                    window
                        .window()
                        .dispatch_event(slint::platform::WindowEvent::Resized {
                            size: size.to_logical(system * scale),
                        });
                }
            }
        }
    }

    pub fn zoom_by(&mut self, steps: i32) {
        let room = self.zoom_room().max(self.play.ui.zoom.min(MOST_ZOOM));
        let wanted = i64::from(self.play.ui.zoom) + i64::from(steps) * i64::from(ZOOM_STEP);
        let zoom = wanted.clamp(i64::from(LEAST_ZOOM), i64::from(room)) as u32;
        self.set_zoom(zoom);
    }

    pub fn set_zoom(&mut self, zoom: u32) {
        self.play.ui.zoom = zoom;
        self.save_ui();
        self.apply_zoom();
        // i18n: the window's zoom level; {0} is a number
        let level = trf("{0} %", &[&zoom]);
        self.show_notice_text(NOTICE_ZOOM, &level);
        self.refresh_app_settings();
    }

    pub fn act(&mut self, action: Action) {
        match action {
            Action::ZoomIn => self.zoom_by(1),
            Action::ZoomOut => self.zoom_by(-1),
            Action::ActualSize => self.set_zoom(100),
            Action::Help | Action::Settings => {
                if let Some(window) = self.window.upgrade() {
                    window.set_page(if action == Action::Help {
                        crate::Page::Help
                    } else {
                        crate::Page::Settings
                    });
                }
            }
            Action::Quit | Action::CloseWindow => {}
        }
    }

    pub(super) fn capture_shortcut(&mut self, id: &str) {
        self.capturing = Action::of_id(id);
        shortcuts::capture(self.capturing.is_some());
        self.refresh_app_settings();
    }

    pub fn captured(&mut self, binding: Option<Binding>) {
        let Some(action) = self.capturing.take() else {
            return;
        };
        shortcuts::capture(false);
        if let Some(binding) = binding {
            let chosen = &mut self.play.ui.shortcuts;
            for other in Action::ALL {
                let mut bound = shortcuts::bindings(other, chosen);
                if other != action && bound.contains(&binding) {
                    bound.retain(|known| *known != binding);
                    chosen.insert(
                        other.id().to_string(),
                        bound.iter().map(Binding::stored).collect(),
                    );
                }
            }
            chosen.insert(action.id().to_string(), vec![binding.stored()]);
            self.save_ui();
            shortcuts::set_table(&self.play.ui.shortcuts);
        }
        self.refresh_app_settings();
    }

    pub(super) fn reset_shortcuts(&mut self) {
        self.play.ui.shortcuts.clear();
        self.capturing = None;
        shortcuts::capture(false);
        self.save_ui();
        shortcuts::set_table(&self.play.ui.shortcuts);
        self.refresh_app_settings();
    }

    pub(super) fn zoom_rows(&self) -> Vec<PropRow> {
        vec![
            // i18n: heading: how large everything in the window is drawn
            heading_row(&tr("Zoom")),
            buttons_row(
                "zoom",
                &[&tr("Zoom Out"), &tr("Actual Size"), &tr("Zoom In")],
            ),
            note_row(&trf(
                // i18n: {0} is a number
                "Everything in the window is drawn at {0} % of the size the desktop asks for. Ctrl and \
                 the mouse wheel zoom as well. The window keeps its size: the zoom \
                 goes only as far as everything still fits in it, so make the window larger to zoom in further.",
                &[&self.play.ui.zoom],
            )),
        ]
    }

    pub(super) fn shortcut_rows(&self) -> Vec<PropRow> {
        let mut rows = vec![heading_row(&tr("Keyboard Shortcuts"))];
        for action in Action::ALL {
            let shown = if self.capturing == Some(action) {
                tr("Press the new keys, or Esc to keep the old ones")
            } else {
                let bound: Vec<String> = shortcuts::bindings(action, &self.play.ui.shortcuts)
                    .iter()
                    .map(Binding::shown)
                    .collect();
                if bound.is_empty() {
                    // i18n: a keyboard shortcut's action has no keys
                    tr("None")
                } else {
                    bound.join(", ")
                }
            };
            rows.push(value_row(
                &format!("shortcut:{}", action.id()),
                &action.name(),
                &shown,
            ));
        }
        rows.push(button_row("reset-shortcuts", &tr("Reset All Shortcuts")));
        rows.push(note_row(&tr(
            "Copying, pasting, duplicating, deleting and moving elements with the arrow keys while an \
             overview page is being edited keep their keys: Ctrl+C, Ctrl+V, Ctrl+D, Delete.",
        )));
        rows
    }
}
