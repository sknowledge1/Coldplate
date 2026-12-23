use std::fs;

use coldplate_engine::events::Category;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Request, telemetry};
use slint::ComponentHandle;

use super::super::props::{
    buttons_row, heading_row, note_row, number_row, picker_row, switch_row, with_help,
};
use super::super::{Awaiting, Controller, sync_props};
use super::desktop::tray_note;
use super::login::{MOST_START_DELAY, app_autostart_entry, set_login_file};
use super::{FlowUnit, TemperatureUnit};
use crate::icon::{self, Finish};

impl Controller {
    pub(in crate::controller) fn refresh_app_settings(&mut self) {
        let ui = &self.play.ui;
        // i18n: a heading in the settings, above the language, the design, the icon and the zoom
        let mut rows = vec![heading_row(&tr("Appearance"))];
        rows.extend(self.language_rows());
        rows.extend(self.design_rows());
        rows.push(with_help(
            picker_row(
                "icon",
                &tr("Icon"),
                &Finish::ALL.map(Finish::name),
                Finish::ALL
                    .iter()
                    .position(|finish| *finish == ui.icon)
                    .unwrap_or(0),
            ),
            &if std::env::var_os("FLATPAK_ID").is_some() {
                tr("The task bar and application menu keep the copper icon.")
            } else {
                tr("An open window keeps its old icon.")
            },
        ));
        rows.extend(self.zoom_rows());
        let sending = self.demo_telemetry.map_or_else(telemetry::enabled, Ok);
        rows.extend([
            heading_row(&tr("Privacy")),
            switch_row(
                "telemetry",
                &tr("Send anonymous telemetry"),
                sending.as_ref().copied().unwrap_or(false),
            ),
            note_row(&tr(
                "Sends Aqua Computer models, system and app versions, package and session type to Cloudflare \
                 on first start and weekly. No serial numbers or readings.",
            )),
        ]);
        if sending.is_err() {
            rows.push(note_row(&tr(
                "Coldplate cannot read the telemetry setting. Sending is off.",
            )));
        } else if self.demo_telemetry.is_some() {
            rows.push(note_row(&tr("The demo sends nothing.")));
        } else if telemetry::HOST.is_empty() {
            rows.push(note_row(&tr(
                "This build has no telemetry server. It keeps your choice for later.",
            )));
        }
        rows.extend([
            heading_row(&tr("Units")),
            with_help(
                picker_row(
                    "temperature",
                    &tr("Temperatures in"),
                    &["°C", "°F"],
                    usize::from(ui.temperature == TemperatureUnit::Fahrenheit),
                ),
                &tr("Offsets and hysteresis stay in kelvin. Exports keep the measured unit."),
            ),
            picker_row(
                "flow",
                &tr("Flow in"),
                &["l/h", "l/min", "gal/h (US)", "gal/min (US)"],
                match ui.flow {
                    FlowUnit::LitrePerHour => 0,
                    FlowUnit::LitrePerMinute => 1,
                    FlowUnit::GallonPerHour => 2,
                    FlowUnit::GallonPerMinute => 3,
                },
            ),
            heading_row(&tr("Application Start-Up")),
            with_help(
                switch_row(
                    "autostart-app",
                    &tr("Open the window when I log in"),
                    self.starts_at_login(true),
                ),
                &tr(
                    "Fan control does not need the window. To start only the service, use \"Start the \
                     service when I log in\" on the Service page.",
                ),
            ),
        ]);
        if self.starts_at_login(true) {
            rows.push(number_row(
                "start-delay",
                // i18n: how long Coldplate's window waits after the user logged in before it opens
                &tr("Seconds to wait after logging in"),
                f64::from(ui.start_delay),
                1,
                0,
                (0.0, f64::from(MOST_START_DELAY)),
            ));
        }
        if self.tray_missing {
            rows.push(note_row(&tray_note()));
        }
        rows.extend(self.shortcut_rows());
        rows.extend([
            // i18n: a heading in the settings, above the buttons for the menu at the left
            heading_row(&tr("Navigation")),
            buttons_row(
                "navigation",
                &[&tr("Edit Menu Order"), &tr("Add an OCTO Overview Page")],
            ),
        ]);
        sync_props(&self.play.app_settings, rows);
    }

    pub(in crate::controller) fn set_app_setting(&mut self, key: &str, text: &str) {
        match key {
            "telemetry" => {
                let on = text == "1";
                if let Some(value) = &mut self.demo_telemetry {
                    *value = on;
                } else if let Err(error) = telemetry::set_enabled(on) {
                    // i18n: {0} is the file error
                    self.problem(&trf("Cannot save the telemetry setting. {0}", &[&error]));
                }
                self.refresh_app_settings();
                return;
            }
            "language" => {
                self.choose_language(text);
                self.refresh_event_log();
                return;
            }
            "design" => {
                self.choose_design(text);
                return;
            }
            "title-bar" => {
                self.play.ui.own_title_bar = text == "1";
                self.show_design();
            }
            "temperature" => {
                self.play.ui.temperature = if text == "1" {
                    TemperatureUnit::Fahrenheit
                } else {
                    TemperatureUnit::Celsius
                };
            }
            "flow" => {
                self.play.ui.flow = match text {
                    "1" => FlowUnit::LitrePerMinute,
                    "2" => FlowUnit::GallonPerHour,
                    "3" => FlowUnit::GallonPerMinute,
                    _ => FlowUnit::LitrePerHour,
                };
            }
            "autostart-app" if self.login_portal.is_some() => {
                self.choose_login(true, text == "1");
                self.refresh_app_settings();
                return;
            }
            "autostart-app" => {
                let delay = self.play.ui.start_delay;
                if let Some(file) = self.login_file(true)
                    && let Err(error) =
                        set_login_file(&file, (text == "1").then(|| app_autostart_entry(delay)))
                {
                    self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
                }
                self.play.ui.login_window = self.starts_at_login(true);
                self.save_ui();
                self.refresh_app_settings();
                return;
            }
            "icon" => {
                let Some(finish) = text
                    .parse::<usize>()
                    .ok()
                    .and_then(|choice| Finish::ALL.get(choice).copied())
                else {
                    return;
                };
                self.play.ui.icon = finish;
                self.send(Request::SetIcon { finish }, Awaiting::Other);
                if std::env::var_os("FLATPAK_ID").is_some() {
                    if let Some(window) = self.window.upgrade() {
                        crate::taskbar::show(window.window(), finish);
                    }
                } else if self.changes_desktop {
                    match icon::set_desktop_finish(finish) {
                        Ok(()) => icon::announce(),
                        Err(error) => self.problem(&match finish {
                            // i18n: {0} is what the system said went wrong
                            Finish::Copper => trf(
                                "The tray has the copper icon now, but the copy for the task bar could not be \
                                 written: {0}",
                                &[&error],
                            ),
                            // i18n: {0} is what the system said went wrong
                            Finish::Black => trf(
                                "The tray has the black icon now, but the copy for the task bar could not be \
                                 written: {0}",
                                &[&error],
                            ),
                            // i18n: {0} is what the system said went wrong
                            Finish::White => trf(
                                "The tray has the white icon now, but the copy for the task bar could not be \
                                 written: {0}",
                                &[&error],
                            ),
                        }),
                    }
                }
            }
            "start-delay" => {
                let Ok(seconds) = text.trim().parse::<f64>() else {
                    self.refresh_app_settings();
                    return;
                };
                self.play.ui.start_delay = seconds.clamp(0.0, f64::from(MOST_START_DELAY)) as u32;
                self.rewrite_login_files();
            }
            "navigation" if text == "1" => {
                self.add_starter_page();
                return;
            }
            "zoom" => {
                match text {
                    "0" => self.zoom_by(-1),
                    "2" => self.zoom_by(1),
                    _ => self.set_zoom(100),
                }
                return;
            }
            "reset-shortcuts" => {
                self.reset_shortcuts();
                return;
            }
            shortcut if shortcut.starts_with("shortcut:") => {
                self.capture_shortcut(&shortcut["shortcut:".len()..]);
                return;
            }
            "open-kept-folder" => {
                self.open_folder_of("kept");
            }
            "open-settings-folder" => {
                self.open_folder_of("settings");
                return;
            }
            "open-log-folder" => {
                self.open_folder_of("logs");
                return;
            }
            "open-screenshot-folder" => {
                self.open_folder_of("screenshots");
                return;
            }
            "navigation" => {
                if let Some(window) = self.window.upgrade() {
                    window.set_nav_open(true);
                    window.set_page(crate::Page::Sorting);
                }
                return;
            }
            "reset-event-log" => {
                if let Some(folder) = &self.events_folder {
                    for category in Category::ALL {
                        let _ = fs::remove_file(category.path_in(folder));
                    }
                }
                self.refresh_event_log();
                return;
            }
            _ => return,
        }
        self.save_ui();
        self.refresh_app_settings();
        if matches!(key, "temperature" | "flow") {
            self.refresh_static();
            self.units_changed();
            self.refresh_live();
        }
    }
}
