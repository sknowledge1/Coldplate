use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use coldplate_ipc::values::{self, ValueInfo};
use slint::{ComponentHandle, ModelRc, VecModel};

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
    search: String,
    toggled: HashSet<String>,
    marked: String,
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

fn rows(
    catalogue: &[&ValueInfo],
    taken: &[String],
    search: &str,
    toggled: &HashSet<String>,
    text: impl Fn(&ValueInfo) -> String,
) -> Vec<ValueRow> {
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

    let mut rows = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for ((_, path), info) in placed {
        let mut visible = true;
        for (depth, folder) in path.iter().enumerate() {
            let id = key(&path[..=depth]);
            let open = !search.is_empty() || (depth == 0) != toggled.contains(&id);
            if current.get(depth) != Some(folder) {
                current.truncate(depth);
                current.push(folder.clone());
                if visible {
                    rows.push(ValueRow {
                        id: id.into(),
                        folder: true,
                        open,
                        depth: depth as i32,
                        name: folder.into(),
                        ..ValueRow::default()
                    });
                }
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
                picked: taken.contains(&info.id),
                ..ValueRow::default()
            });
        }
    }
    rows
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
            "log" => true,
            _ => self.host_id(id).is_some(),
        }
    }

    pub(super) fn choose_host_source(&mut self, sensor: i32, id: &str) {
        if let Some(id) = self.host_id(id) {
            self.set_host_source(sensor, &id);
        }
    }

    pub(super) fn open_source_panel(&mut self, kind: &str) {
        self.sources.kind = kind.to_string();
        self.sources.taken = Some(match kind {
            "log" => self.log_sources(),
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
        self.sources.marked.clear();
        self.refresh_source_panel();
    }

    pub(super) fn close_source_panel(&mut self) {
        self.sources.taken = None;
        sync(&self.sources.rows, Vec::new());
    }

    pub(super) fn search_sources(&mut self, text: &str) {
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

    pub(super) fn mark_source(&mut self, id: &str) {
        self.sources.marked = id.to_string();
        self.refresh_source_panel();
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
        let marked = shown
            .iter()
            .find(|row| !row.folder && row.id == *panel.marked);
        let sources = window.global::<Sources>();
        sources.set_can_keep(marked.is_some_and(|row| !row.picked));
        sources.set_marked(panel.marked.as_str().into());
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
