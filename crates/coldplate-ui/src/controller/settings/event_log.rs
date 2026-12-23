use std::fs;
use std::path::PathBuf;

use coldplate_engine::events::Category;
use coldplate_ipc::i18n::tr;
use slint::{ComponentHandle, Model};

use super::super::Controller;
use crate::{EventLogRow, Play};

const MOST_EVENT_LINES: usize = 2000;

impl Controller {
    pub(in crate::controller) fn refresh_event_log(&mut self) {
        let rows: Vec<EventLogRow> = Category::ALL
            .iter()
            .map(|&category| {
                let (name, help, on) = match category {
                    Category::Window => (
                        // i18n: the event log of what went wrong in Coldplate's window
                        tr("Window"),
                        String::new(),
                        self.play.ui.log_window,
                    ),
                    Category::Service => (
                        // i18n: the event log of what Coldplate's service did
                        tr("Service"),
                        String::new(),
                        self.play.service.log_service,
                    ),
                    Category::Outputs => (
                        // i18n: the event log of the output actions that ran
                        tr("Output Actions"),
                        tr("Only actions with Note each run switched on."),
                        self.play.service.log_outputs,
                    ),
                };
                EventLogRow {
                    name: name.into(),
                    help: help.into(),
                    on,
                    written: self.event_log_written(category),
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
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_page() != crate::Page::Settings {
            return;
        }
        let play = window.global::<Play>();
        let written = Category::ALL
            .iter()
            .map(|&category| self.event_log_written(category));
        if !written.eq(play.get_event_logs().iter().map(|row| row.written)) {
            self.refresh_event_log();
        }
        if self.event_log_shown.is_none() {
            return;
        }
        let text = self.event_log_text();
        if play.get_event_log() != text.as_str() {
            play.set_event_log(text.into());
        }
    }

    fn event_log_path(&self, category: Category) -> Option<PathBuf> {
        self.events_folder
            .as_ref()
            .map(|folder| category.path_in(folder))
    }

    fn event_log_written(&self, category: Category) -> bool {
        self.event_log_path(category)
            .is_some_and(|file| file.is_file())
    }

    fn event_log_file(&self, index: i32) -> Option<PathBuf> {
        usize::try_from(index)
            .ok()
            .and_then(|index| Category::ALL.get(index))
            .and_then(|&category| self.event_log_path(category))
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
