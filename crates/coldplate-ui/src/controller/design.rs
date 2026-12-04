use std::path::Path;

use coldplate_ipc::i18n::{tr, trc};
use slint::ComponentHandle;

use super::Controller;
use super::props::{heading_row, note_row, picker_row, switch_row};
use super::settings::{Design, UiSettings};
use crate::appearance::{Look, Preference, Rgb};
use crate::{PropRow, Theme};

const DESIGNS: [Design; 3] = [Design::Automatic, Design::Light, Design::Dark];

#[derive(Default)]
pub(super) struct DesignState {
    asked: Option<Design>,
    desktop: Preference,
    look: Look,
}

fn colour((red, green, blue): Rgb) -> slint::Color {
    slint::Color::from_rgb_u8(red, green, blue)
}

fn dark_colour((red, green, blue): Rgb) -> bool {
    let light = 0.2126 * f32::from(red) + 0.7152 * f32::from(green) + 0.0722 * f32::from(blue);
    light < 128.0
}

pub(super) fn is_dark(design: Design, desktop: Preference) -> bool {
    match design {
        Design::Light => false,
        Design::Dark => true,
        Design::Automatic => desktop == Preference::Dark,
    }
}

fn stored_choice(folder: &Path) -> Design {
    std::fs::read_to_string(folder.join("ui.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<UiSettings>(&text).ok())
        .map(|ui| ui.design)
        .unwrap_or_default()
}

impl Controller {
    fn follows_desktop(&self) -> bool {
        self.design.asked.unwrap_or(self.play.ui.design) == Design::Automatic
    }

    pub(super) fn dark(&self) -> bool {
        match self.design.look.scheme.filter(|_| self.follows_desktop()) {
            Some(scheme) => dark_colour(scheme.window),
            None => is_dark(
                self.design.asked.unwrap_or(self.play.ui.design),
                self.design.desktop,
            ),
        }
    }

    pub(super) fn show_design(&mut self) {
        if let Some(window) = self.window.upgrade() {
            window.set_own_title_bar(self.play.ui.own_title_bar);
            let theme = window.global::<Theme>();
            let look = self.design.look;
            let scheme = look.scheme.filter(|_| self.follows_desktop());
            theme.set_dark(self.dark());
            theme.set_scheme(scheme.is_some());
            theme.set_high_contrast(look.high_contrast);
            theme.set_still(look.still);
            if let Some(scheme) = scheme {
                theme.set_k_window(colour(scheme.window));
                theme.set_k_window_alt(colour(scheme.window_alt));
                theme.set_k_view(colour(scheme.view));
                theme.set_k_header(colour(scheme.header));
                theme.set_k_button(colour(scheme.button));
                theme.set_k_text(colour(scheme.text));
                theme.set_k_text_dim(colour(scheme.text_dim));
                theme.set_k_selection(colour(scheme.selection));
                theme.set_k_selection_text(colour(scheme.selection_text));
                theme.set_k_focus(colour(scheme.focus));
                theme.set_k_negative(colour(scheme.negative));
                theme.set_k_neutral(colour(scheme.neutral));
                theme.set_k_positive(colour(scheme.positive));
            }
            let accent = scheme
                .map(|scheme| scheme.selection)
                .or(look.accent.filter(|_| self.follows_desktop()));
            theme.set_accented(accent.is_some());
            if let Some(accent) = accent {
                theme.set_k_accent(colour(accent));
            }
        }
        self.refresh_lines();
    }

    pub fn desktop_look(&mut self, look: Look) {
        self.design.look = look;
        self.show_design();
    }

    pub(super) fn design_rows(&self) -> Vec<PropRow> {
        let names = [
            // i18n: a choice of the window's design: light or dark, or the colour scheme, as the desktop prefers
            trc("design", "Follow the system"),
            // i18n: a choice of the window's design: light colours
            tr("Light"),
            // i18n: a choice of the window's design: dark colours
            tr("Dark"),
        ];
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let chosen = DESIGNS
            .iter()
            .position(|design| *design == self.play.ui.design)
            .unwrap_or(0);
        vec![
            // i18n: whether the window is light or dark
            heading_row(&tr("Design")),
            picker_row("design", &tr("Design"), &names, chosen),
            note_row(&tr(
                "\"Follow the system\" does what the desktop prefers for applications, and changes over when \
                 that changes: on KDE Plasma it takes the colours of the colour scheme, elsewhere the light or dark \
                 design with the desktop's accent colour; a desktop with no preference gets the light design, \
                 unless its GTK theme is a dark one. The design applies at once.",
            )),
            switch_row(
                "title-bar",
                &tr("Hide the desktop's title bar"),
                self.play.ui.own_title_bar,
            ),
            note_row(&tr(
                "The page heading then takes its place: the buttons at its right minimise, maximise and close \
                 the window; drag the heading to move the window, double-click it to maximise the window and, \
                 on Wayland, right-click it for the window menu. The edges still resize the window.",
            )),
        ]
    }

    pub(super) fn choose_design(&mut self, place: &str) {
        let Some(design) = place
            .parse::<usize>()
            .ok()
            .and_then(|place| DESIGNS.get(place))
        else {
            return;
        };
        self.play.ui.design = *design;
        self.design.asked = None;
        self.save_ui();
        self.refresh_app_settings();
        self.show_design();
    }

    pub fn show_design_once(&mut self, design: Design) {
        self.design.asked = Some(design);
        self.show_design();
    }

    pub fn desktop_prefers(&mut self, preference: Preference) {
        self.design.desktop = preference;
        self.show_design();
    }

    pub fn follow_design(&mut self) {
        let Some(folder) = self.play.ui_path.as_deref().and_then(Path::parent) else {
            return;
        };
        let stored = stored_choice(folder);
        if stored != self.play.ui.design {
            self.play.ui.design = stored;
            self.show_design();
        }
    }
}
