use coldplate_ipc::i18n::{self, tr};
use slint::{ComponentHandle, Model};

use super::super::Controller;
use crate::{Pages, icon};

pub(super) fn tray_note() -> String {
    let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|part| part.eq_ignore_ascii_case("gnome"))
    });
    if gnome && std::env::var_os("FLATPAK_ID").is_some() {
        tr(
            "GNOME shows no tray icons. Coldplate keeps controlling the fans and is listed under Background \
             Apps in the quick settings, where it can also be stopped. For a tray icon, install the extension \
             \"AppIndicator and KStatusNotifierItem Support\" from extensions.gnome.org or your distribution's \
             packages, then log out and in again.",
        )
    } else if gnome {
        tr(
            "GNOME shows no tray icons. Coldplate keeps controlling the fans in the background. The Service \
             page shows whether the service runs, and its Stop button ends it. For a tray icon, install the \
             extension \"AppIndicator and KStatusNotifierItem Support\" from extensions.gnome.org or your \
             distribution's packages, then log out and in again.",
        )
    } else {
        tr(
            "This desktop shows no tray icons. Coldplate keeps controlling the fans in the background; open it \
             from the application menu.",
        )
    }
}

impl Controller {
    pub(in crate::controller) fn show_page_asked(&mut self, page: &str, desktop: bool) {
        if desktop {
            if let Some(put) = &self.desktop {
                put(Some(page.to_string()).filter(|page| !page.is_empty()));
            }
            return;
        }
        let Some(position) = self.page_names().iter().position(|name| name == page) else {
            return;
        };
        if let Some(window) = self.window.upgrade() {
            window.set_page(crate::Page::Overview);
        }
        self.show_page(position as i32);
    }

    pub fn set_changes_desktop(&mut self) {
        self.changes_desktop = true;
        if std::env::var_os("FLATPAK_ID").is_none() && icon::desktop_finish() != self.play.ui.icon {
            let _ = icon::set_desktop_finish(self.play.ui.icon);
        }
    }

    pub fn set_desktop(&mut self, put: Box<dyn Fn(Option<String>)>) {
        self.desktop = Some(put);
    }

    pub fn desktop_page(&self) -> Option<String> {
        Some(self.play.ui.desktop_page.clone()).filter(|page| !page.is_empty())
    }

    pub fn set_desktop_page(&mut self, page: Option<&str>) {
        let page = page.unwrap_or_default();
        if self.play.ui.desktop_page != page {
            self.play.ui.desktop_page = page.to_string();
            self.save_ui();
        }
        self.refresh_desktop_mark();
    }

    pub(in crate::controller) fn refresh_desktop_mark(&mut self) {
        let index = self
            .desktop_page()
            .and_then(|page| self.page_names().iter().position(|name| *name == page))
            .map_or(-1, |index| index as i32);
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_desktop_page(index);
        }
    }

    pub fn tray_arrived(&mut self, shown: bool) {
        self.tray_missing = !shown;
        self.refresh_app_settings();
        let note = if shown || self.play.ui.tray_note_seen {
            String::new()
        } else {
            tray_note()
        };
        if let Some(window) = self.window.upgrade()
            && !window.get_desktop_mode()
        {
            window.global::<crate::App>().set_tray_note(note.into());
        }
    }

    pub(in crate::controller) fn tray_note_dismissed(&mut self) {
        self.play.ui.tray_note_seen = true;
        self.save_ui();
        if let Some(window) = self.window.upgrade() {
            window.global::<crate::App>().set_tray_note("".into());
        }
    }

    pub(in crate::controller) fn ask_for_page(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        let wanted = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)
            .and_then(|device| device.missing.row_data(app.get_other_missing() as usize));
        self.create_report(wanted.as_ref().map(|page| page.request.as_str()));
    }

    pub(in crate::controller) fn create_report(&mut self, wanted: Option<&str>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let result = std::env::current_exe().and_then(|path| {
            let mut command = std::process::Command::new(path);
            let dark = window.global::<crate::Theme>().get_dark();
            command.args([
                "--collect",
                "--language",
                i18n::language(),
                "--design",
                if dark { "dark" } else { "light" },
            ]);
            if window.global::<crate::App>().get_demo() {
                command.arg("--demo");
            }
            if let Some(page) = wanted {
                command.args(["--wanted", page]);
            }
            command.spawn()
        });
        match result {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(_) => self.problem(&tr("Could not open the device collector.")),
        }
    }

    pub(in crate::controller) fn open_project_page(&mut self) {
        self.star_ask_ended();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        window.global::<crate::App>().set_unopened_page("".into());
        let weak = window.as_weak();
        crate::update::open_or(env!("CARGO_PKG_REPOSITORY"), move || {
            let _ = weak.upgrade_in_event_loop(|window| {
                window
                    .global::<crate::App>()
                    .set_unopened_page(env!("CARGO_PKG_REPOSITORY").into());
                window.set_page(crate::Page::Help);
            });
        });
    }
}
