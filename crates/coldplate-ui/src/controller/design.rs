use std::path::Path;

use coldplate_ipc::i18n::tr;
use slint::ComponentHandle;

use super::Controller;
use super::props::{heading_row, note_row, picker_row};
use super::settings::{Design, UiSettings};
use crate::appearance::Preference;
use crate::{PropRow, Theme};

const DESIGNS: [Design; 3] = [Design::Automatic, Design::Light, Design::Dark];

#[derive(Default)]
pub(super) struct DesignState {
    asked: Option<Design>,
    desktop: Preference,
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
    pub(super) fn dark(&self) -> bool {
        is_dark(
            self.design.asked.unwrap_or(self.play.ui.design),
            self.design.desktop,
        )
    }

    pub(super) fn show_design(&mut self) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Theme>().set_dark(self.dark());
        }
        self.refresh_lines();
    }

    pub(super) fn design_rows(&self) -> Vec<PropRow> {
        let names = [
            // i18n: a choice of the window's design: light or dark as the desktop prefers
            tr("Automatic"),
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
                "Automatic follows what the desktop prefers for applications, and changes over when that \
                 changes; a desktop with no preference gets the light design, unless its GTK theme is a dark one. \
                 The design applies at once.",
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
