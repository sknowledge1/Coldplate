use std::collections::HashSet;
use std::rc::Rc;

use coldplate_ipc::values::ValueInfo;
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
    search: String,
    toggled: HashSet<String>,
    marked: String,
    rows: Rc<VecModel<ValueRow>>,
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

fn place(info: &ValueInfo) -> (usize, Vec<String>) {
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
    catalogue: &[ValueInfo],
    taken: &[String],
    search: &str,
    toggled: &HashSet<String>,
    text: impl Fn(&ValueInfo) -> String,
) -> Vec<ValueRow> {
    let mut placed: Vec<_> = catalogue
        .iter()
        .map(|info| (place(info), info))
        .filter(|((_, path), info)| {
            search.is_empty()
                || info.name.to_lowercase().contains(search)
                || path
                    .iter()
                    .any(|folder| folder.to_lowercase().contains(search))
        })
        .collect();
    let key = |path: &[String]| path.join(SEPARATOR);
    let mut first = std::collections::HashMap::new();
    let mut roots = std::collections::HashMap::new();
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
    pub(super) fn open_source_panel(&mut self, kind: &str) {
        self.sources.taken = Some(match kind {
            "log" => self.log_sources(),
            _ => Vec::new(),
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
        let shown = rows(
            &self.catalogue,
            taken,
            &panel.search,
            &panel.toggled,
            |info| self.value_text(info, self.reading(&info.id)),
        );
        let marked = shown
            .iter()
            .find(|row| !row.folder && row.id == *panel.marked);
        let sources = window.global::<Sources>();
        sources.set_can_keep(marked.is_some_and(|row| !row.picked));
        sources.set_marked(panel.marked.as_str().into());
        sync(&panel.rows, shown);
    }

    pub(super) fn source_tiles(&self, ids: &[String]) -> Vec<SourceTile> {
        ids.iter()
            .map(|id| match self.info(id) {
                Some(info) => {
                    let (_, path) = place(info);
                    SourceTile {
                        id: id.into(),
                        name: info.name.as_str().into(),
                        device: path.first().map(Into::into).unwrap_or_default(),
                        path: path.get(1..).unwrap_or_default().join(" / ").into(),
                        missing: false,
                    }
                }
                None => SourceTile {
                    id: id.into(),
                    name: id.into(),
                    missing: true,
                    ..SourceTile::default()
                },
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(id: &str, path: &[&str], name: &str) -> ValueInfo {
        ValueInfo {
            id: id.into(),
            path: path.iter().map(|folder| (*folder).to_string()).collect(),
            name: name.into(),
            title: name.into(),
            unit: "",
            decimals: 0,
            scale: 1.0,
        }
    }

    fn catalogue() -> Vec<ValueInfo> {
        vec![
            value(
                "host/coldplate/global-profile",
                &["PC", "Coldplate"],
                "Profile",
            ),
            value("host/time/hour", &["PC", "Time"], "Hour"),
            value("host/time/second", &["PC", "Time"], "Second"),
            value("host/time/utc/second", &["PC", "Time", "UTC"], "Second"),
            value("host/quadro/1/flow", &["PC", "QUADRO"], "Flow"),
            value("host/virtual/a", &["PC", "Virtual Sensors"], "Sum"),
            value("host/input/a", &["PC", "Input Values"], "Dial"),
            value("host/hwmon/k10/temp1", &["PC", "Processor"], "Core"),
            value("host/drive/a/free", &["PC", "Drives", "SSD"], "Free"),
            value("octo/sensor1", &["OCTO", "Temperature sensors"], "Water"),
        ]
    }

    fn shown(search: &str, open: &[&str]) -> Vec<String> {
        let toggled = open.iter().map(|key| key.replace('/', SEPARATOR)).collect();
        rows(&catalogue(), &[], search, &toggled, |_| String::new())
            .iter()
            .map(|row| format!("{}{}", " ".repeat(row.depth as usize), row.name))
            .collect()
    }

    #[test]
    fn the_top_folders_are_open_and_the_others_in_the_order_of_the_panel() {
        assert_eq!(
            shown("", &[]),
            [
                "PC",
                " Hardware Monitor",
                " Time",
                " Input Values",
                " Virtual Sensors",
                " Coldplate",
                " QUADRO",
                "OCTO",
                " Temperature sensors",
            ]
        );
    }

    #[test]
    fn a_folder_shows_its_folders_before_its_values() {
        let rows = shown("", &["PC/Time", "PC/Hardware Monitor"]);
        assert_eq!(
            rows[1..8],
            [
                " Hardware Monitor",
                "  Processor",
                "  Drives",
                " Time",
                "  UTC",
                "  Second",
                "  Hour",
            ]
        );
    }

    #[test]
    fn a_search_opens_the_folders_of_what_it_finds() {
        assert_eq!(
            shown("ssd", &[]),
            ["PC", " Hardware Monitor", "  Drives", "   SSD", "    Free"]
        );
        assert!(shown("nothing", &[]).is_empty());
    }
}
