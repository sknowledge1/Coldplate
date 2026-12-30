use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use coldplate_engine::session::MOST_VALUES;
use coldplate_ipc::values::{self, ValueInfo};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{Controller, sync};
use crate::i18n::tr;
use crate::{SourceTile, Sources, ValueRow};

const HARDWARE: [&str; 6] = ["system/", "hwmon/", "nvidia/", "drive/", "net/", "demo/"];
const TIMES: [&str; 10] = [
    "second",
    "minute",
    "hour",
    "day",
    "day-of-week",
    "day-of-year",
    "month",
    "year",
    "unix",
    "uptime",
];
const SEPARATOR: &str = "\u{1f}";

#[derive(Default)]
pub(super) struct SourcePanel {
    taken: Option<Vec<String>>,
    kind: String,
    log: Option<String>,
    marked: String,
    search: String,
    toggled: HashSet<String>,
    anchor: Option<String>,
    rows: Rc<VecModel<ValueRow>>,
    known: HashMap<String, SourceTile>,
}

impl SourcePanel {
    pub(super) fn install(window: &crate::AppWindow) -> Self {
        let panel = Self::default();
        window
            .global::<Sources>()
            .set_rows(ModelRc::from(panel.rows.clone()));
        panel
    }
}

pub(super) fn place(info: &ValueInfo) -> (usize, Vec<String>) {
    let mut path = info.path.clone();
    let Some(id) = info.id.strip_prefix("host/") else {
        return (usize::MAX, path);
    };
    let hardware = HARDWARE.iter().any(|prefix| id.starts_with(prefix));
    let folder = tr("Hardware Monitor");
    if hardware && path.get(1) != Some(&folder) {
        path.insert(1.min(path.len()), folder);
    }
    let ranks = ["time/", "audio/", "input/", "virtual/", "coldplate/"];
    let rank = if hardware {
        0
    } else {
        ranks
            .iter()
            .position(|prefix| id.starts_with(prefix))
            .map_or(ranks.len() + 1, |place| place + 1)
    };
    (rank, path)
}

fn time_place(id: &str) -> usize {
    id.strip_prefix("host/time/").map_or(0, |id| {
        let key = id.strip_prefix("utc/").unwrap_or(id).trim_end_matches('s');
        TIMES
            .iter()
            .position(|time| *time == key)
            .unwrap_or(TIMES.len())
    })
}

fn ordered_matches<'a>(
    catalogue: &[&'a ValueInfo],
    search: &str,
) -> impl Iterator<Item = (Vec<String>, &'a ValueInfo)> {
    let mut placed: Vec<_> = catalogue
        .iter()
        .map(|info| (place(info), *info))
        .filter(|((_, path), info)| {
            search.is_empty()
                || info.name.to_lowercase().contains(search)
                || path
                    .iter()
                    .any(|folder| folder.to_lowercase().contains(search))
        })
        .collect();
    let key = |path: &[String]| path.join(SEPARATOR);
    let mut first = HashMap::new();
    let mut roots = HashMap::new();
    placed.sort_by_key(|((rank, path), info)| {
        let next = roots.len();
        (
            *roots.entry(path.first().cloned()).or_insert(next),
            *rank,
            time_place(&info.id),
        )
    });
    for (index, ((_, path), _)) in placed.iter().enumerate() {
        for depth in 1..=path.len() {
            first.entry(key(&path[..depth])).or_insert(index);
        }
    }
    placed.sort_by_key(|((_, path), _)| {
        (1..=path.len())
            .map(|depth| first[&key(&path[..depth])])
            .chain([usize::MAX])
            .collect::<Vec<_>>()
    });

    placed.into_iter().map(|((_, path), info)| (path, info))
}

fn rows(
    catalogue: &[&ValueInfo],
    taken: &[String],
    search: &str,
    toggled: &HashSet<String>,
    text: impl Fn(&ValueInfo) -> String,
) -> Vec<ValueRow> {
    let mut rows = Vec::new();
    // A folder is selected only if every matching descendant is, even when folded.
    let mut folders = Vec::new();
    let taken: HashSet<_> = taken.iter().collect();
    let mut current: Vec<String> = Vec::new();
    for (path, info) in ordered_matches(catalogue, search) {
        let picked = taken.contains(&info.id);
        let mut visible = true;
        for (depth, folder) in path.iter().enumerate() {
            let id = path[..=depth].join(SEPARATOR);
            let open = !search.is_empty() || (depth == 0) != toggled.contains(&id);
            if current.get(depth) != Some(folder) {
                current.truncate(depth);
                current.push(folder.clone());
                if visible {
                    folders.truncate(depth);
                    folders.push(rows.len());
                    rows.push(ValueRow {
                        id: id.into(),
                        picked: true,
                        folder: true,
                        open,
                        depth: depth as i32,
                        name: folder.into(),
                        ..ValueRow::default()
                    });
                }
            }
            if visible && !picked {
                rows[folders[depth]].picked = false;
            }
            visible &= open;
        }
        current.truncate(path.len());
        if visible {
            rows.push(ValueRow {
                id: info.id.as_str().into(),
                depth: path.len() as i32,
                name: info.name.as_str().into(),
                value: text(info).into(),
                picked,
                ..ValueRow::default()
            });
        }
    }
    rows
}

fn set_values(values: &mut Vec<String>, ids: impl IntoIterator<Item = String>, select: bool) {
    if select {
        let mut seen: HashSet<_> = values.iter().cloned().collect();
        values.extend(ids.into_iter().filter(|id| seen.insert(id.clone())));
    } else {
        let removed: HashSet<_> = ids.into_iter().collect();
        values.retain(|id| !removed.contains(id));
    }
}

impl Controller {
    fn host_id(&self, id: &str) -> Option<String> {
        let id = id
            .strip_prefix("host/")
            .map_or_else(|| format!("{}{id}", values::STATE_PREFIX), str::to_string);
        self.host_sensors
            .iter()
            .any(|sensor| sensor.id == id && values::offered_to_software_sensors(sensor))
            .then_some(id)
    }

    pub(super) fn host_value_id(id: &str) -> String {
        id.strip_prefix(values::STATE_PREFIX)
            .map_or_else(|| format!("host/{id}"), str::to_string)
    }

    fn source_fits(&self, id: &str) -> bool {
        match self.sources.kind.as_str() {
            "override" => self
                .override_picking()
                .is_some_and(|part| self.override_can_follow(part, id)),
            sensor if sensor.parse::<usize>().is_ok() => self.host_id(id).is_some(),
            _ => true,
        }
    }

    pub(super) fn choose_host_source(&mut self, sensor: i32, id: &str) {
        if let Some(id) = self.host_id(id) {
            self.set_host_source(sensor, &id);
        }
    }

    pub(super) fn open_source_panel(&mut self, kind: &str) {
        self.sources.kind = kind.to_string();
        self.sources.log = None;
        self.sources.marked.clear();
        self.sources.taken = Some(match kind {
            "log" => {
                let log = self.chosen_log();
                let values = log.map(|log| log.values.clone());
                self.sources.log = log.map(|log| log.id.clone());
                values.unwrap_or_default()
            }
            "export" => self.export_sources(),
            "output" => self.form_data(),
            "override" => self.override_followed().into_iter().collect(),
            sensor => sensor
                .parse::<usize>()
                .ok()
                .and_then(|sensor| self.host_sources.get(sensor.checked_sub(1)?)?.as_deref())
                .map(Self::host_value_id)
                .into_iter()
                .collect(),
        });
        self.sources.search.clear();
        self.sources.toggled.clear();
        self.sources.anchor = None;
        self.refresh_source_panel();
    }

    pub(super) fn close_source_panel(&mut self) {
        self.sources.taken = None;
        sync(&self.sources.rows, Vec::new());
    }

    pub(super) fn search_sources(&mut self, text: &str) {
        self.sources.anchor = None;
        self.sources.search = text.trim().to_lowercase();
        if self.sources.search.is_empty() {
            self.sources.toggled.clear();
        }
        self.refresh_source_panel();
    }

    pub(super) fn toggle_source_folder(&mut self, key: &str) {
        if !self.sources.search.is_empty() {
            return;
        }
        if !self.sources.toggled.remove(key) {
            self.sources.toggled.insert(key.to_string());
        }
        self.refresh_source_panel();
    }

    pub(super) fn mark_source(&mut self, index: i32, range: bool) {
        let panel = &mut self.sources;
        let Some(values) = &mut panel.taken else {
            return;
        };
        let index = index as usize;
        let Some(row) = panel.rows.row_data(index).filter(|row| !row.folder) else {
            return;
        };
        if panel.log.is_none() {
            panel.marked = row.id.to_string();
            self.refresh_source_panel();
            return;
        }
        let anchor = panel.anchor.as_ref().filter(|_| range).and_then(|id| {
            panel
                .rows
                .iter()
                .enumerate()
                .find(|(_, row)| !row.folder && row.id == *id)
        });
        if let Some((start, anchor)) = anchor {
            let ids = (start.min(index)..=start.max(index))
                .filter_map(|i| panel.rows.row_data(i))
                .filter(|row| !row.folder)
                .map(|row| row.id.to_string());
            set_values(values, ids, anchor.picked);
        } else {
            panel.anchor = Some(row.id.to_string());
            set_values(values, [row.id.to_string()], !row.picked);
        }
        self.refresh_source_panel();
    }

    pub(super) fn mark_folder(&mut self, key: &str, select: bool) {
        let panel = &mut self.sources;
        let Some(values) = &mut panel.taken else {
            return;
        };
        panel.anchor = None;
        let folder: Vec<_> = key.split(SEPARATOR).map(str::to_owned).collect();
        let catalogue: Vec<&ValueInfo> = self.catalogue.iter().collect();
        let ids = ordered_matches(&catalogue, &panel.search)
            .filter(|(path, _)| key.is_empty() || path.starts_with(&folder))
            .map(|(_, info)| info.id.clone());
        set_values(values, ids, select);
        self.refresh_source_panel();
    }

    fn changed_log(&self, values: &[String]) -> Option<usize> {
        let id = self.sources.log.as_ref()?;
        let index = self
            .data
            .logs
            .iter()
            .position(|state| &state.log.id == id)?;
        let log = &self.data.logs[index].log;
        (values.len() <= MOST_VALUES && values != log.values).then_some(index)
    }

    pub(super) fn keep_sources(&mut self) {
        if let Some(values) = self.sources.taken.take()
            && let Some(index) = self.changed_log(&values)
        {
            self.data.logs[index].log.values = values;
            self.send_logs();
        }
    }

    pub(super) fn refresh_source_panel(&self) {
        let (Some(taken), Some(window)) = (&self.sources.taken, self.window.upgrade()) else {
            return;
        };
        let panel = &self.sources;
        let offered: Vec<&ValueInfo> = self
            .catalogue
            .iter()
            .filter(|info| self.source_fits(&info.id))
            .collect();
        let shown = rows(&offered, taken, &panel.search, &panel.toggled, |info| {
            self.value_text(info, self.reading(&info.id))
        });
        let sources = window.global::<Sources>();
        if panel.log.is_some() {
            sources.set_count(taken.len() as i32);
            sources.set_limit(MOST_VALUES as i32);
            sources.set_can_keep(self.changed_log(taken).is_some());
        } else {
            let marked = shown
                .iter()
                .find(|row| !row.folder && row.id == *panel.marked);
            sources.set_can_keep(marked.is_some_and(|row| !row.picked));
            sources.set_marked(panel.marked.as_str().into());
        }
        sync(&panel.rows, shown);
    }

    pub(super) fn source_tiles(&mut self, ids: &[String]) -> Vec<SourceTile> {
        ids.iter()
            .map(|id| {
                let found = self.info(id).map(|info| {
                    let (_, path) = place(info);
                    SourceTile {
                        id: id.into(),
                        name: info.name.as_str().into(),
                        device: path.first().map(Into::into).unwrap_or_default(),
                        path: path.get(1..).unwrap_or_default().join(" / ").into(),
                        missing: false,
                    }
                });
                if let Some(tile) = found {
                    self.sources.known.insert(id.clone(), tile.clone());
                    return tile;
                }
                let known = self.sources.known.get(id).cloned();
                SourceTile {
                    missing: true,
                    ..known.unwrap_or_else(|| SourceTile {
                        id: id.into(),
                        name: id.into(),
                        ..SourceTile::default()
                    })
                }
            })
            .collect()
    }
}
