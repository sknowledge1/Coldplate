use std::path::Path;

use coldplate_ipc::Request;
use coldplate_ipc::i18n::{self, tr};
use slint::ComponentHandle;

use super::props::{heading_row, note_row, picker_row};
use super::settings::UiSettings;
use super::{Awaiting, Controller};
use crate::{AppWindow, PropRow};

#[derive(Default)]
pub(super) struct LanguageState {
    asked: Option<&'static str>,
    told: bool,
}

pub(super) fn stored_choice(folder: Option<&Path>) -> String {
    folder
        .and_then(|folder| std::fs::read_to_string(folder.join("ui.json")).ok())
        .and_then(|text| serde_json::from_str::<UiSettings>(&text).ok())
        .map(|ui| ui.language)
        .unwrap_or_default()
}

pub(super) fn speak(window: &AppWindow, code: &'static str) {
    i18n::set_language(code);
    if let Err(error) = slint::select_bundled_translation(code) {
        eprintln!("coldplate: the window's own texts stay as they are: {error}");
    }
    slint::private_unstable_api::re_exports::WindowInner::from_pub(window.window())
        .context()
        .set_locale("en");
}

impl Controller {
    fn language(&self) -> &'static str {
        self.language
            .asked
            .unwrap_or_else(|| i18n::language_for(&self.play.ui.language))
    }

    pub(super) fn language_rows(&self) -> Vec<PropRow> {
        let languages = i18n::languages();
        let follow = tr("Follow the system");
        let names: Vec<&str> = std::iter::once(follow.as_str())
            .chain(languages.iter().map(|language| language.name))
            .collect();
        let chosen = languages
            .iter()
            .position(|language| language.code == self.play.ui.language)
            .map_or(0, |place| place + 1);
        vec![
            heading_row(&tr("Language")),
            picker_row("language", &tr("Language"), &names, chosen),
            note_row(&tr(
                "The language applies at once, here and in what the service writes. A text that has no \
                 translation yet is shown in English.",
            )),
        ]
    }

    pub(super) fn choose_language(&mut self, place: &str) {
        let Ok(place) = place.parse::<usize>() else {
            return;
        };
        let choice = match place.checked_sub(1) {
            None => "",
            Some(index) => match i18n::languages().get(index) {
                Some(language) => language.code,
                None => return,
            },
        };
        self.play.ui.language = choice.to_string();
        self.language.asked = None;
        self.save_ui();
        self.send_service();
        self.language_changed();
    }

    pub fn show_in(&mut self, code: &str) -> bool {
        let Some(language) = i18n::languages()
            .iter()
            .find(|language| language.code == code)
        else {
            return false;
        };
        self.language.asked = Some(language.code);
        self.language_changed();
        true
    }

    pub fn follow_language(&mut self) {
        let Some(folder) = self.play.ui_path.as_deref().and_then(Path::parent) else {
            return;
        };
        let stored = stored_choice(Some(folder));
        if stored != self.play.ui.language {
            self.play.ui.language = stored;
            self.language_changed();
        }
    }

    fn language_changed(&mut self) {
        if let Some(window) = self.window.upgrade() {
            speak(&window, self.language());
        }
        self.refresh_texts();
    }

    pub(super) fn refresh_texts(&mut self) {
        self.models.history_ticks.set_vec(super::history_ticks());
        self.refresh_block_kinds();
        self.refresh_static();
        self.refresh_live();
        self.refresh_profiles();
        self.refresh_changed_notice();
        self.show_aquaero();
        self.show_quadro_comparison();
        self.refresh_device_names();
        self.show_flow(false);
        self.refresh_app_settings();
        self.refresh_service_settings();
        self.refresh_accounts();
        self.refresh_profiles_page();
        self.refresh_hotkeys();
        self.refresh_logs();
        self.refresh_chart_name();
        self.refresh_exports();
        self.refresh_desktop_mark();
    }

    pub(super) fn send_service(&mut self) {
        self.play
            .service
            .language
            .clone_from(&self.play.ui.language);
        self.language.told = true;
        let settings = self.play.service.clone();
        self.send(Request::SetService { settings }, Awaiting::Play);
    }

    pub(super) fn service_reached(&mut self) {
        self.language.told = false;
    }

    pub(super) fn service_language_arrived(&mut self) {
        self.follow_language();
        if !self.language.told && self.play.service.language != self.play.ui.language {
            self.send_service();
        }
    }
}
