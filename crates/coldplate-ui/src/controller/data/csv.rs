use std::path::PathBuf;

use coldplate_ipc::Request;
use coldplate_ipc::i18n::tr;
use coldplate_ipc::logfile::{CsvColumn, CsvTime, Layout};
use slint::ComponentHandle as _;

use super::super::props::{buttons_row, heading_row, note_row, picker_row, switch_row, text_row};
use super::{Awaiting, Controller, Data, PropRow, moment_of, moment_text, now};

pub(super) struct CsvSettings {
    pub available: bool,
    pub log: Option<String>,
    pub time: CsvTime,
    /// How the two exports of the Analysis page are laid out.
    pub layout: Layout,
    ids: bool,
    range: Option<(String, String)>,
}

impl Default for CsvSettings {
    fn default() -> Self {
        Self {
            available: false,
            log: None,
            time: CsvTime::default(),
            layout: Layout::Windows,
            ids: false,
            range: None,
        }
    }
}

/// The choice between the two layouts of a file.
pub(super) fn layouts() -> [(Layout, String); 2] {
    [
        // i18n: a file is laid out as the manufacturer's Windows software writes it
        (Layout::Windows, tr("Like the Windows software")),
        (Layout::Coldplate, "Coldplate".to_string()),
    ]
}

pub(super) fn layout_place(layout: Layout) -> usize {
    layouts()
        .iter()
        .position(|(one, _)| *one == layout)
        .unwrap_or(0)
}

pub(super) fn layout_at(text: &str) -> Option<Layout> {
    let place = text.parse::<usize>().ok()?;
    layouts().get(place).map(|(layout, _)| *layout)
}

impl CsvSettings {
    /// The rows of the chart setup.
    pub(super) fn file_rows(&self) -> Vec<PropRow> {
        let names = layouts().map(|(_, name)| name);
        let mut rows = vec![picker_row(
            "file-layout",
            // i18n: how the columns, names and times of an exported file are written
            &tr("File layout"),
            &names.each_ref().map(String::as_str),
            layout_place(self.layout),
        )];
        if self.layout.is_own() {
            rows.push(self.time_row());
        }
        rows
    }

    pub(super) fn is_open_for(&self, log: &str) -> bool {
        self.available && self.log.as_deref() == Some(log)
    }

    pub(super) fn time_row(&self) -> PropRow {
        picker_row(
            "csv-time",
            &tr("CSV timestamps"),
            &[
                tr("Unix seconds").as_str(),
                tr("ISO 8601 (UTC)").as_str(),
                tr("Local date and time").as_str(),
            ],
            self.time as usize,
        )
    }

    pub(super) fn rows(&self) -> Vec<PropRow> {
        let mut rows = vec![
            heading_row(&tr("Export Log as CSV")),
            note_row(&tr(
                "Include all sensors at the original sampling interval.",
            )),
            switch_row(
                "csv-range",
                &tr("Limit the time range"),
                self.range.is_some(),
            ),
        ];
        if let Some((from, to)) = &self.range {
            rows.push(text_row("csv-from", &tr("From (local time)"), from));
            rows.push(text_row("csv-to", &tr("To (local time)"), to));
        }
        rows.push(self.time_row());
        rows.push(switch_row("csv-ids", &tr("Include sensor IDs"), self.ids));
        rows.push(buttons_row("csv-save", &[&tr("Save CSV…"), &tr("Back")]));
        rows
    }
}

impl Controller {
    pub(super) fn set_file_layout(&mut self, text: &str) {
        if let Some(layout) = layout_at(text) {
            self.data.csv.layout = layout;
        }
        self.refresh_setup();
    }

    pub(super) fn set_csv_time(&mut self, text: &str) {
        self.data.csv.time = match text {
            "1" => CsvTime::Iso8601,
            "2" => CsvTime::Local,
            _ => CsvTime::Unix,
        };
        self.refresh_setup();
        self.refresh_logs();
    }

    pub(super) fn csv_setting(&mut self, index: usize, key: &str, text: &str) {
        if key == "csv-time" {
            return self.set_csv_time(text);
        }
        let open = self.data.csv.is_open_for(&self.data.logs[index].log.id);
        if !open && key != "csv-open" {
            return;
        }
        let state = &self.data.logs[index];
        let csv = &mut self.data.csv;
        match key {
            "csv-open" => {
                csv.log = Some(state.log.id.clone());
                csv.range = None;
            }
            "csv-range" => {
                csv.range = (text == "1").then(|| {
                    let end = now();
                    (moment_text(state.since.unwrap_or(end)), moment_text(end))
                });
            }
            "csv-from" | "csv-to" => {
                if let Some((from, to)) = &mut csv.range {
                    let field = if key == "csv-from" { from } else { to };
                    *field = text.to_owned();
                }
            }
            "csv-ids" => csv.ids = text == "1",
            "csv-save" if text == "0" => {
                if let Some(window) = self.window.upgrade() {
                    window.global::<Data>().invoke_export_log_csv();
                }
                return;
            }
            "csv-save" => csv.log = None,
            _ => return,
        }
        self.refresh_logs();
    }

    // Capture the log, range and column identities before opening the file chooser.
    pub fn prepare_log_csv(&mut self) -> Option<impl FnOnce(&mut Controller, PathBuf) + use<>> {
        let csv = &self.data.csv;
        let log = csv.log.clone().filter(|_| csv.available)?;
        let index = self
            .data
            .logs
            .iter()
            .position(|state| state.log.id == log)?;
        let (from, to) = if let Some((start, end)) = &csv.range {
            let (Some(from), Some(to)) = (moment_of(start), moment_of(end)) else {
                self.problem(&tr("Enter both local times as YYYY-MM-DD HH:MM:SS."));
                return None;
            };
            if from > to {
                self.problem(&tr("The end must be at or after the start."));
                return None;
            }
            (from, to)
        } else {
            (0, now())
        };
        let time = csv.time;
        let columns = self
            .values_of(index)
            .into_iter()
            .map(|id| {
                let scale = self.conversions.get(&id).copied().unwrap_or((1.0, 0.0));
                let info = self.info(&id);
                CsvColumn::sensor(id, info, scale, csv.ids)
            })
            .collect();
        Some(move |controller: &mut Controller, path| {
            let awaiting = Awaiting::LogExport(PathBuf::clone(&path));
            controller.send(
                Request::ExportLogCsv {
                    log,
                    from,
                    to,
                    path,
                    columns,
                    time,
                },
                awaiting,
            );
        })
    }
}
