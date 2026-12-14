use std::fs;
use std::path::PathBuf;

use coldplate_engine::events::Category;
use coldplate_ipc::i18n::tr;
use slint::ComponentHandle;

use super::super::Controller;
use crate::{EventLogRow, Play};

const MOST_EVENT_LINES: usize = 2000;

impl Controller {
    pub(in crate::controller) fn refresh_event_log(&mut self) {
        let rows: Vec<EventLogRow> = Category::ALL
            .iter()
            .map(|&category| {
                let (name, about, on) = match category {
                    Category::Window => (
                        // i18n: the event log of what went wrong in Coldplate's window
                        tr("The window"),
                        tr("Problems the window had"),
                        self.play.ui.log_window,
                    ),
                    Category::Service => (
                        // i18n: the event log of what Coldplate's service did
                        tr("The service"),
                        tr("Starting and stopping, devices coming and going, what the service did and what went wrong"),
                        self.play.service.log_service,
                    ),
                    Category::Outputs => (
                        // i18n: the event log of the output actions that ran
                        tr("Output Actions"),
                        tr("Each run of an output action that is set to note its runs, with its name and message"),
                        self.play.service.log_outputs,
                    ),
                };
                EventLogRow {
                    name: name.into(),
                    about: about.into(),
                    on,
                }
            })
            .collect();
        let shown = self.event_log_shown;
        let text = self.event_log_text();
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_event_logs(slint::ModelRc::new(slint::VecModel::from(rows)));
            play.set_event_log_shown(
                shown
                    .and_then(|shown| Category::ALL.iter().position(|&category| category == shown))
                    .map_or(-1, |place| place as i32),
            );
            play.set_event_log(text.into());
        }
    }

    fn event_log_text(&self) -> String {
        match (self.event_log_shown, &self.events_folder) {
            (Some(category), Some(folder)) => {
                let text = fs::read_to_string(category.path_in(folder)).unwrap_or_default();
                let lines: Vec<&str> = text.lines().collect();
                let newest = &lines[lines.len().saturating_sub(MOST_EVENT_LINES)..];
                if newest.is_empty() {
                    tr("Nothing has been noted yet.")
                } else {
                    newest.join("\n")
                }
            }
            _ => String::new(),
        }
    }

    pub(in crate::controller) fn follow_event_log(&mut self) {
        if self.event_log_shown.is_none() {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_page() != crate::Page::Settings {
            return;
        }
        let text = self.event_log_text();
        let play = window.global::<Play>();
        if play.get_event_log() != text.as_str() {
            play.set_event_log(text.into());
        }
    }

    fn event_log_file(&self, index: i32) -> Option<PathBuf> {
        usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index))
            .zip(self.events_folder.as_ref())
            .map(|(category, folder)| category.path_in(folder))
            .filter(|file| file.is_file())
    }

    pub(in crate::controller) fn switch_event_log(&mut self, index: i32, on: bool) {
        match usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index))
        {
            Some(Category::Window) => {
                self.play.ui.log_window = on;
                self.save_ui();
            }
            Some(Category::Service) => {
                self.play.service.log_service = on;
                self.send_service();
            }
            Some(Category::Outputs) => {
                self.play.service.log_outputs = on;
                self.send_service();
            }
            None => return,
        }
        self.refresh_event_log();
    }

    pub(in crate::controller) fn show_event_log(&mut self, index: i32) {
        if index >= 0 && self.event_log_file(index).is_none() {
            return;
        }
        self.event_log_shown = usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index).copied());
        self.refresh_event_log();
    }

    pub(in crate::controller) fn open_event_log(&mut self, index: i32) {
        let Some(file) = self.event_log_file(index) else {
            return;
        };
        self.open_in_desktop(file);
    }
}
