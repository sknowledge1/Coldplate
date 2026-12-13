use std::fs;

use coldplate_engine::events::Category;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Request, telemetry};
use slint::ComponentHandle;

use super::super::props::{button_row, heading_row, note_row, number_row, picker_row, switch_row};
use super::super::{Awaiting, Controller, sync_props};
use super::desktop::tray_note;
use super::login::{MOST_START_DELAY, app_autostart_entry, set_login_file};
use super::{FlowUnit, TemperatureUnit};
use crate::icon::{self, Finish};

impl Controller {
    pub(in crate::controller) fn refresh_app_settings(&mut self) {
        let ui = &self.play.ui;
        let mut rows = self.language_rows();
        rows.extend(self.design_rows());
        let sending = self.demo_telemetry.map_or_else(telemetry::enabled, Ok);
        rows.extend([
            heading_row(&tr("Privacy")),
            switch_row(
                "telemetry",
                &tr("Send anonymous telemetry"),
                sending.as_ref().copied().unwrap_or(false),
            ),
            note_row(&tr(
                "To help choose what to test, Coldplate sends Aqua Computer models, system and app versions, \
                 package and session type to Cloudflare on first start and weekly. \
                 No serial numbers or readings are sent.",
            )),
        ]);
        if sending.is_err() {
            rows.push(note_row(&tr(
                "Coldplate cannot read the telemetry setting. Sending is off.",
            )));
        } else if self.demo_telemetry.is_some() {
            rows.push(note_row(&tr(
                "The demo sends nothing. This choice lasts until you close it.",
            )));
        } else if telemetry::HOST.is_empty() {
            rows.push(note_row(&tr(
                "This build has no telemetry server. It keeps your choice for later.",
            )));
        }
        rows.extend([
            heading_row(&tr("Units")),
            picker_row(
                "temperature",
                &tr("Temperatures in"),
                &["°C", "°F"],
                usize::from(ui.temperature == TemperatureUnit::Fahrenheit),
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
            note_row(&tr(
                "Units apply wherever values are shown and typed: overview pages, the quick view, \
                 the data log and the pages that set up the device. Offsets and hysteresis stay in \
                 kelvin; exports write each value in the unit it is measured in.",
            )),
            heading_row(&tr("Application Start-Up")),
            switch_row(
                "autostart-app",
                &tr("Open the window when I log in"),
                self.starts_at_login(true),
            ),
            number_row(
                "start-delay",
                // i18n: how long Coldplate's window waits after the user logged in before it opens
                &tr("Wait after logging in (seconds)"),
                f64::from(ui.start_delay),
                1,
                0,
                (0.0, f64::from(MOST_START_DELAY)),
            ),
            note_row(&if self.tray_missing {
                tr(
                    "The wait holds for the window only. For fan control without the window, switch on \"Start \
                     the service when I log in\" on the Service page: the service starts at once and then waits \
                     its own start delay, set there.",
                )
            } else {
                tr(
                    "The wait holds for the window only. For fan control and the tray icon without the window, \
                     switch on \"Start the service when I log in\" on the Service page: the service starts at \
                     once and then waits its own start delay, set there.",
                )
            }),
            note_row(&if self.tray_missing {
                tray_note()
            } else {
                tr(
                    "The icon in the system tray belongs to the service and stays while it runs, with the window \
                     closed too. Its menu opens the window, switches global profiles, sets the input values marked \
                     for it and quits Coldplate. Closing the window leaves the service running.",
                )
            }),
            heading_row(&tr("Icon")),
            picker_row(
                "icon",
                // i18n: what the icon is made to look like: copper, black or white
                &tr("Finish"),
                &Finish::ALL.map(Finish::name),
                Finish::ALL
                    .iter()
                    .position(|finish| *finish == ui.icon)
                    .unwrap_or(0),
            ),
            note_row(&if std::env::var_os("FLATPAK_ID").is_some() {
                tr(
                    "The icon in the tray changes at once, and so does the open window's own icon where the \
                     desktop shows it, as in the window switcher of KDE Plasma. The task bar of KDE Plasma and \
                     the application menu keep the copper icon.",
                )
            } else {
                tr(
                    "The icon in the tray changes at once. The task bar and the application menu show the icon the \
                     desktop finds for Coldplate: for black or white, a copy is put into your own icon folder and \
                     the desktop is told to look again. A window that is open keeps the icon it was opened with.",
                )
            }),
        ]);
        rows.extend(self.zoom_rows());
        rows.extend(self.shortcut_rows());
        rows.extend([
            heading_row(&tr("Overview Pages")),
            button_row(
                "make-page",
                &tr("Add an OCTO Overview Page"),
            ),
            note_row(&tr(
                "An OCTO Coldplate has seen before can be unplugged. For a QUADRO, choose Add Overview Page on its System page.",
            )),
            heading_row(&tr("Menu Order")),
            note_row(&tr(
                "Puts the overview pages and the devices in the navigation in another order. The \
                 sections themselves keep their places.",
            )),
            button_row("edit-menu", &tr("Edit Menu Order")),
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
            "make-page" => {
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
            "edit-menu" => {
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
