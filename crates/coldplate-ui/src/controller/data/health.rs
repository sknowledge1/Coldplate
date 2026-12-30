use std::collections::BTreeMap;
use std::rc::Rc;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_engine::health::{self, Report};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::values::ValueInfo;
use slint::{ComponentHandle, VecModel};

use super::{Controller, Data, sync};
use crate::ItemRow;

type Drives = BTreeMap<String, Report>;

#[derive(Default)]
pub(super) struct Health {
    reports: Drives,
    query: Option<JoinHandle<Drives>>,
    checked: Option<Instant>,
    pub(super) details: Rc<VecModel<ItemRow>>,
}

impl Health {
    fn poll(&mut self, demo: bool) {
        if demo {
            self.reports.entry("demo".into()).or_insert_with(|| Report {
                model: "NVMe SSD".into(),
                remaining: Some(93),
                reads: Some(61_700_000_000_000),
                writes: Some(42_600_000_000_000),
                celsius: Some(43),
                hours: Some(6240),
                cycles: Some(408),
                unsafe_shutdowns: Some(3),
                warnings: Some(Vec::new()),
                ..Report::default()
            });
        } else if let Some(query) = self.query.take() {
            if query.is_finished() {
                self.reports = query.join().unwrap_or_default();
            } else {
                self.query = Some(query);
            }
        } else if self
            .checked
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(60))
        {
            self.checked = Some(Instant::now());
            self.query = Builder::new()
                .name("drive health".into())
                .spawn(|| health::drives().unwrap_or_default())
                .ok();
        }
    }

    pub(super) fn report(&self, id: &str) -> Option<&Report> {
        self.reports.get(id.strip_prefix("smart/")?)
    }
}

pub(super) fn warning(report: &Report) -> bool {
    report.warnings.as_ref().is_some_and(|w| !w.is_empty())
}

pub(super) fn status(report: &Report) -> String {
    match &report.warnings {
        None => tr("Unavailable"),
        Some(w) if w.is_empty() => tr("No warnings"),
        Some(_) => tr("Warning"),
    }
}

fn describe(code: &str) -> String {
    match code {
        "spare" => tr("Low spare capacity"),
        "temperature" => tr("Temperature outside safe range"),
        "degraded" => tr("Reduced reliability"),
        "readonly" => tr("Drive is read-only"),
        "volatile_mem" => tr("Memory backup failed"),
        "pmr_readonly" => tr("Persistent memory is unreliable or read-only"),
        "failing" => tr("Drive reports imminent failure"),
        _ => tr("Drive reports a critical warning"),
    }
}

fn bytes(n: u64) -> String {
    for (size, unit) in [
        (1_000_000_000_000, "TB"),
        (1_000_000_000, "GB"),
        (1_000_000, "MB"),
    ] {
        if n >= size {
            return format!("{:.2} {unit}", n as f64 / size as f64);
        }
    }
    format!("{n} B")
}

impl Controller {
    // Only Quick View gets these rows. They are never numeric inputs to a curve or log.
    pub(super) fn health_rows(&mut self) -> Vec<ValueInfo> {
        let Some(window) = self.window.upgrade() else {
            return Vec::new();
        };
        let demo = window.global::<crate::App>().get_demo();
        if !demo && !self.play.service.monitor.drives {
            self.data.health.reports.clear();
            self.data.health.query = None;
            self.data.health.checked = None;
            return Vec::new();
        }
        if window.get_page() != crate::Page::QuickView {
            return Vec::new();
        }
        self.data.health.poll(demo);
        let reports = &self.data.health.reports;
        let drives = tr("Drives");
        let computer = tr("This computer");
        let mut folders = self
            .catalogue
            .iter()
            .filter_map(|v| match v.path.as_slice() {
                [root, group, model] if root == &computer && group == &drives => {
                    Some((model.clone(), &v.path))
                }
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let mut rows = Vec::new();
        let mut add = |id: String, path: Vec<String>| {
            let name = tr("Drive Health");
            rows.push(ValueInfo {
                id,
                title: path[2].clone(),
                name,
                path,
                unit: "",
                decimals: 0,
                scale: 1.0,
            });
        };
        for (name, report) in reports {
            let model = &report.model;
            let label = format!("{model} ({name})");
            let duplicate = reports.values().filter(|r| r.model == *model).count() > 1;
            let folder = folders
                .remove(&label)
                .or_else(|| (!duplicate).then(|| folders.remove(model)).flatten());
            let path = folder.cloned().unwrap_or_else(|| {
                vec![
                    computer.clone(),
                    drives.clone(),
                    if duplicate { label } else { model.clone() },
                ]
            });
            add(format!("smart/{name}"), path);
        }
        if self.data.health.query.is_none() || !reports.is_empty() {
            for (model, path) in folders {
                add(format!("smart/missing/{model}"), path.clone());
            }
        }
        rows
    }

    pub(super) fn show_health(&self, data: &Data, info: &ValueInfo) {
        let fallback = Report::default();
        let report = self.data.health.report(&info.id).unwrap_or(&fallback);
        let checked = if info.id == "smart/demo" {
            tr("Demo")
        } else if report.updated == 0 {
            tr("SMART data unavailable")
        } else {
            let at = chrono::DateTime::from_timestamp(report.updated as i64, 0)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            trf("Last checked {0}", &[&at])
        };
        data.set_selected(info.id.as_str().into());
        data.set_selected_title(info.title.as_str().into());
        data.set_selected_value(checked.into());
        let mut rows = Vec::new();
        let mut add = |label: String, value: Option<String>, alert| {
            rows.push(ItemRow {
                name: label.into(),
                detail: value.unwrap_or_else(|| tr("Not reported")).into(),
                active: alert,
                ..ItemRow::default()
            })
        };
        let warnings = if warning(report) {
            report.warnings.as_ref().map(|w| {
                w.iter()
                    .map(|c| describe(c))
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
        } else {
            Some(status(report))
        };
        // i18n: current SMART alerts reported by this drive
        add(tr("Critical Warnings"), warnings, warning(report));
        add(
            // i18n: estimated percentage of SSD endurance left
            tr("Estimated Life Remaining"),
            report.remaining.map(|n| format!("{n}%")),
            false,
        );
        // i18n: data read by the host since the drive was new
        add(tr("Lifetime Reads"), report.reads.map(bytes), false);
        // i18n: data written by the host since the drive was new
        add(tr("Lifetime Writes"), report.writes.map(bytes), false);
        add(
            tr("Temperature"),
            report
                .celsius
                .map(|n| self.device_temperature_text(Some(n * 100))),
            false,
        );
        add(
            // i18n: total hours the drive has been powered on
            tr("Powered On"),
            report.hours.map(|h| format!("{h} h")),
            false,
        );
        add(
            // i18n: number of times power was applied to the drive
            tr("Power Cycles"),
            report.cycles.map(|n| n.to_string()),
            false,
        );
        add(
            // i18n: times the drive lost power without a shutdown notification
            tr("Unsafe Shutdowns"),
            report.unsafe_shutdowns.map(|n| n.to_string()),
            false,
        );
        sync(&self.data.health.details, rows);
    }
}
