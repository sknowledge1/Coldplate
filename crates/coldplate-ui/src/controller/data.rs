use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coldplate_engine::session::{MOST_NAME_LEN, MOST_OF_A_KIND};
use coldplate_ipc::i18n::{tr, tr_later, tr_static, trf};
use coldplate_ipc::logfile::{self, ChartSeries, Layout, LogFile};
use coldplate_ipc::play::duration_text;
use coldplate_ipc::values::{Source, ValueInfo};
use coldplate_ipc::{
    ExportFormat, ExportSet, LOG_INTERVAL, LOG_KEEP, LogSeries, LogSet, LogState, Request,
};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::props::{
    button_row, colour_row, number_row, picker_row, refusing, slider_row, splice_props, switch_row,
    text_row,
};
use super::times::time_row;
use super::{Awaiting, Controller, VISIBLE_SAMPLES, sync, sync_props};
use crate::chart;
use crate::logchart::{
    self, Ask, Figure, Gaps, Ink, Line, Mark, Query, Series, Setup, View, time_label,
};
use crate::pages::drawing::{self, Align, Brush, Motion, Shape};
use crate::pages::palette::Colour;
use crate::{
    AxisTick, CalendarDay, ChartData, ChartMark, ClockTime, Data, ExportCard, LogCard, LogLine,
    LogSource, LogSourceDetail, Prim, PropRow, SourceTile, ValueRow,
};

mod csv;
mod health;

const EXPORT_NAME: &str = "coldplate-values";
const MEMORY_FOLDER: &str = "/dev/shm";
const EXPORT_TYPES: [(&str, bool, ExportFormat); 5] = [
    (tr_later("XML File Export"), false, ExportFormat::Xml),
    (tr_later("Json File Export"), false, ExportFormat::Json),
    (tr_later("CSV Log File"), false, ExportFormat::Csv),
    (tr_later("Shared Memory Export"), true, ExportFormat::Xml),
    (
        // i18n: an export type: the values are kept in the computer's memory for other programs, as JSON
        tr_later("Shared Memory Export, JSON"),
        true,
        ExportFormat::Json,
    ),
];
// i18n: about an automatic export that is laid out as the Windows software writes it
const IN_WORLD_TIME: &str = tr_later("Its times are in UTC, as the Windows software writes them.");
const PATH_SEPARATOR: &str = "\u{1f}";
const SHORTEST: u64 = 60;
const LONGEST: u64 = 400 * 86_400;
const LINE_COLOURS: [u32; 10] = [
    0x56aad7, 0xe0a020, 0x6fbf73, 0xd65c8c, 0xb39ddb, 0xf2795b, 0x4dd0c1, 0xdce775, 0xa1887f,
    0x90a4ae,
];
const LIGHT_LINE_COLOURS: [u32; 10] = [
    0x2f7bb0, 0xa86f00, 0x3c8c40, 0xc23f72, 0x7e5fbf, 0xc8502f, 0x16897c, 0x6f7a10, 0x8a6c60,
    0x607480,
];
const HOUR: u64 = 3600;
const REFUSED_WITH_CLICK: Duration = Duration::from_secs(2);
const DAY: u64 = 86_400;
const KEEP: [(u64, &str); 6] = [
    // i18n: a choice of how long a log keeps its data
    (HOUR, tr_later("1 hour")),
    // i18n: a choice of how long a log keeps its data
    (12 * HOUR, tr_later("12 hours")),
    // i18n: a choice of how long a log keeps its data
    (DAY, tr_later("1 day")),
    // i18n: a choice of how long a log keeps its data: 30 days
    (30 * DAY, tr_later("1 month")),
    // i18n: a choice of how long a log keeps its data: 182 days
    (182 * DAY, tr_later("6 months")),
    // i18n: a choice of how long a log keeps its data: 365 days
    (365 * DAY, tr_later("1 year")),
];
const INTERVALS: [(u64, &str); 6] = [
    // i18n: a choice of how often a log is written
    (1, tr_later("every second")),
    // i18n: a choice of how often a log is written
    (5, tr_later("every 5 seconds")),
    // i18n: a choice of how often a log is written
    (10, tr_later("every 10 seconds")),
    // i18n: a choice of how often a log is written
    (60, tr_later("every minute")),
    // i18n: a choice of how often a log is written
    (600, tr_later("every 10 minutes")),
    // i18n: a choice of how often a log is written
    (1800, tr_later("every 30 minutes")),
];
const PAGE_QUERIES: u32 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LineLook {
    pub colour: Colour,
    pub thickness: f32,
    pub fill: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedChart {
    pub name: String,
    #[serde(default)]
    pub series: Vec<Series>,
    #[serde(default)]
    pub setup: Setup,
    #[serde(default)]
    pub marks: Vec<Mark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub looks: HashMap<String, LineLook>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_gaps: Option<bool>,
}

impl SavedChart {
    fn new(name: String, chart: &Chart) -> Self {
        Self {
            name,
            series: chart.series.clone(),
            setup: chart.setup.clone(),
            marks: chart.marks.clone(),
            log: None,
            span: None,
            hidden: Vec::new(),
            looks: HashMap::new(),
            connect_gaps: None,
        }
    }

    fn series_with(&self, logs: &[LogState], title: impl Fn(&str) -> String) -> Vec<Series> {
        let Some(log) = self.log.as_ref().filter(|_| self.series.is_empty()) else {
            return self.series.clone();
        };
        let Some(state) = logs.iter().find(|state| &state.log.id == log) else {
            return Vec::new();
        };
        let mut values = state.log.values.clone();
        for id in &state.logged {
            if !values.contains(id) {
                values.push(id.clone());
            }
        }
        values
            .into_iter()
            .filter(|value| !self.hidden.contains(value))
            .map(|value| {
                let look = self.looks.get(&value);
                Series {
                    log: log.clone(),
                    name: title(&value),
                    query: Query::Latest {
                        seconds: self.span.unwrap_or(3600).clamp(SHORTEST, LONGEST),
                    },
                    thickness: look.map_or(logchart::NEW_THICKNESS, |look| {
                        look.thickness
                            .clamp(logchart::THICKNESS.0, logchart::THICKNESS.1)
                    }),
                    colour: look.map(|look| look.colour),
                    fill: look.is_some_and(|look| look.fill),
                    hidden: false,
                    fill_colour: None,
                    gaps: if self.connect_gaps.unwrap_or(false) {
                        Gaps::Fill
                    } else {
                        Gaps::Hide
                    },
                    follow_source: super::aquaero::slot(&value).map(|_| true),
                    value,
                }
            })
            .collect()
    }
}

pub(super) enum Deletion {
    Item(i32, String),
    Profile(String),
    Octo {
        serial: String,
        review: String,
    },
    Stretch {
        log: String,
        value: String,
        from: u64,
        to: u64,
    },
    Readings(String),
    Log(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Chart {
    series: Vec<Series>,
    setup: Setup,
    marks: Vec<Mark>,
}

type LogGroup = ((String, u64, u64), Vec<usize>);
type PageData = (u64, Vec<Option<LogSeries>>);

#[derive(Default)]
struct Tiles(Vec<Rc<VecModel<SourceTile>>>);

impl Tiles {
    fn show(&mut self, cards: Vec<Vec<SourceTile>>) {
        self.0.resize_with(cards.len(), Rc::default);
        for (model, tiles) in self.0.iter().zip(cards) {
            sync(model, tiles);
        }
    }

    fn of(&self, card: usize) -> ModelRc<SourceTile> {
        self.0
            .get(card)
            .map_or_else(ModelRc::default, |model| ModelRc::from(model.clone()))
    }
}

pub(super) struct DataState {
    search: String,
    toggled: HashSet<String>,
    selected: Option<String>,
    chart_plot: (f32, f32),
    health: health::Health,
    drives: Vec<ValueInfo>,

    pub(super) logs: Vec<LogState>,
    csv: csv::CsvSettings,
    pub(super) exports: Vec<ExportSet>,
    exports_confirmed: Vec<ExportSet>,
    export_problems: BTreeMap<String, String>,
    exporting: Vec<PathBuf>,

    chart: Chart,
    read: Vec<Option<LogSeries>>,
    asked: HashMap<usize, (u32, usize)>,
    view: View,
    canvas: (f32, f32),
    // How far along the chart the pointer is, from 0 to 1.
    pointer: Option<f64>,
    legend: Rc<VecModel<LogLine>>,
    figure: Figure,
    source_query: Query,
    checked_sources: HashSet<(String, String)>,
    held: Option<(Option<u64>, Option<u64>, u64)>,
    held_query: u32,
    deleting: Option<Deletion>,
    query: u32,
    demo_chart: bool,
    named: bool,

    charts: Vec<SavedChart>,
    charts_path: Option<PathBuf>,
    page_data: HashMap<String, PageData>,
    page_queries: HashMap<u32, (String, Vec<usize>)>,
    next_page_query: u32,

    rows: Rc<VecModel<ValueRow>>,
    chart_ticks: Rc<VecModel<AxisTick>>,
    export_cards: Rc<VecModel<ExportCard>>,
    export_tiles: Tiles,
    log_cards: Rc<VecModel<LogCard>>,
    csv_form: Rc<VecModel<PropRow>>,
    // An open form or file dialog must not reach a new log through the ID of a deleted one.
    dropped_logs: Vec<String>,
    log_tiles: Tiles,
    keep_later: HashMap<String, u64>,
    keep_refused: Option<Instant>,
    chart_prims: Rc<VecModel<Prim>>,
    marks_model: Rc<VecModel<ChartMark>>,
    sources: Rc<VecModel<LogSource>>,
    source: Option<(String, String)>,
    folded_logs: HashSet<String>,
    /// The first day of the month the calendar shows.
    month: chrono::NaiveDate,
    setup_tabs: Rc<VecModel<SharedString>>,
    setup_settings: Rc<VecModel<PropRow>>,
    lines: Rc<VecModel<LogLine>>,
    line_settings: Rc<VecModel<PropRow>>,
    chart_names: Rc<VecModel<SharedString>>,
}

fn refresh_every(charts: &[(String, u32)], name: &str) -> u64 {
    charts
        .iter()
        .filter(|(other, _)| other == name)
        .map(|(_, refresh)| u64::from(*refresh))
        .min()
        .unwrap_or(300)
        .max(u64::from(crate::pages::model::LOG_CHART_REFRESH.0))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn color(colour: Colour) -> slint::Color {
    slint::Color::from_argb_u8(colour.alpha(), colour.red(), colour.green(), colour.blue())
}

pub(super) fn round_up(value: f64) -> f64 {
    let wanted = (value * 1.1).max(1e-6);
    let magnitude = 10f64.powf(wanted.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * magnitude)
        .find(|&candidate| candidate >= wanted)
        .unwrap_or(10.0 * magnitude)
}

fn latest_chip(place: usize) -> String {
    match place {
        0 => "1h".to_string(),
        1 => "8h".to_string(),
        2 => "1d".to_string(),
        // i18n: a button with a time, kept very short: one week
        3 => tr("1w"),
        4 => tr("1M"),
        5 => tr("1Y"),
        // i18n: a button, kept very short: everything the log holds
        _ => tr("max"),
    }
}

pub(super) fn free_id(stem: &str, taken: &[&str]) -> String {
    (1..)
        .map(|number| {
            if number == 1 {
                stem.to_string()
            } else {
                format!("{stem}-{number}")
            }
        })
        .find(|id| !taken.contains(&id.as_str()))
        .expect("there is always an unused number")
}

fn local(seconds: u64) -> Option<chrono::DateTime<chrono::Local>> {
    let time = chrono::DateTime::from_timestamp(i64::try_from(seconds).ok()?, 0)?;
    Some(time.with_timezone(&chrono::Local))
}

fn moment_text(seconds: u64) -> String {
    local(seconds)
        .map(|time| time.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

fn clock_of(seconds: u64) -> ClockTime {
    use chrono::Timelike as _;

    local(seconds).map_or_else(ClockTime::default, |time| ClockTime {
        hour: time.hour() as i32,
        minute: time.minute() as i32,
        second: time.second() as i32,
    })
}

fn moment_of(text: &str) -> Option<u64> {
    use chrono::TimeZone as _;

    let text = text.trim();
    let naive = ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"]
        .into_iter()
        .find_map(|format| chrono::NaiveDateTime::parse_from_str(text, format).ok())
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .ok()
                .and_then(|day| day.and_hms_opt(0, 0, 0))
        })?;
    let time = chrono::Local.from_local_datetime(&naive).earliest()?;
    u64::try_from(time.timestamp()).ok()
}

fn query_text(query: Query) -> String {
    match query {
        Query::Latest { seconds: 0 } => tr("everything logged"),
        // i18n: how far back a series of a chart reads; {0} is a span such as "1h 30m"
        Query::Latest { seconds } => trf("the last {0}", &[&duration_text(seconds)]),
        // i18n: the stretch a series of a chart reads: {0} is when it begins, {1} when it ends
        Query::Between { from, to } => trf(
            "{0} – {1}",
            &[&time_label(from, true), &time_label(to, true)],
        ),
    }
}

impl DataState {
    pub(super) fn install(data: &Data, folder: Option<PathBuf>) -> Self {
        let charts_path = folder.map(|folder| folder.join("charts.json"));
        let charts = charts_path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let state = Self {
            search: String::new(),
            toggled: HashSet::new(),
            selected: None,
            chart_plot: (0.0, 0.0),
            health: health::Health::default(),
            drives: Vec::new(),
            logs: Vec::new(),
            csv: csv::CsvSettings::default(),
            exports: Vec::new(),
            exports_confirmed: Vec::new(),
            export_problems: BTreeMap::new(),
            exporting: Vec::new(),
            chart: Chart::default(),
            read: Vec::new(),
            asked: HashMap::new(),
            view: View::default(),
            canvas: (0.0, 0.0),
            pointer: None,
            legend: Rc::default(),
            figure: Figure::default(),
            source_query: Query::default(),
            checked_sources: HashSet::new(),
            held: None,
            held_query: 0,
            deleting: None,
            query: 0,
            demo_chart: false,
            named: false,
            charts,
            charts_path,
            page_data: HashMap::new(),
            page_queries: HashMap::new(),
            next_page_query: PAGE_QUERIES,
            rows: Rc::default(),
            chart_ticks: Rc::default(),
            export_cards: Rc::default(),
            export_tiles: Tiles::default(),
            log_cards: Rc::default(),
            csv_form: Rc::default(),
            dropped_logs: Vec::new(),
            log_tiles: Tiles::default(),
            keep_later: HashMap::new(),
            keep_refused: None,
            chart_prims: Rc::default(),
            marks_model: Rc::default(),
            sources: Rc::default(),
            source: None,
            folded_logs: HashSet::new(),
            month: chrono::NaiveDate::default(),
            setup_tabs: Rc::default(),
            setup_settings: Rc::default(),
            lines: Rc::default(),
            line_settings: Rc::default(),
            chart_names: Rc::default(),
        };
        data.set_rows(ModelRc::from(state.rows.clone()));
        data.set_drive_health(ModelRc::from(state.health.details.clone()));
        data.set_chart_ticks(ModelRc::from(state.chart_ticks.clone()));
        data.set_log_cards(ModelRc::from(state.log_cards.clone()));
        data.set_csv_form(ModelRc::from(state.csv_form.clone()));
        data.set_export_cards(ModelRc::from(state.export_cards.clone()));
        card_texts(data);
        data.set_legend(ModelRc::from(state.legend.clone()));
        data.set_chart_prims(ModelRc::from(state.chart_prims.clone()));
        data.set_marks(ModelRc::from(state.marks_model.clone()));
        data.set_sources(ModelRc::from(state.sources.clone()));
        data.set_setup_tabs(ModelRc::from(state.setup_tabs.clone()));
        data.set_setup_settings(ModelRc::from(state.setup_settings.clone()));
        data.set_lines(ModelRc::from(state.lines.clone()));
        data.set_line_settings(ModelRc::from(state.line_settings.clone()));
        data.set_charts(ModelRc::from(state.chart_names.clone()));
        // i18n: the name a chart is saved under until it is given another
        data.set_chart_name(tr("New chart").into());
        state.chart_names.set_vec(
            state
                .chart_names()
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        );
        state
    }

    pub(super) fn chart_names(&self) -> Vec<String> {
        self.charts
            .iter()
            .rev()
            .map(|chart| chart.name.clone())
            .collect()
    }

    fn chart_at(&self, index: i32) -> Option<usize> {
        let index = usize::try_from(index).ok()?;
        (index < self.charts.len()).then(|| self.charts.len() - 1 - index)
    }

    fn save_charts(&self) -> std::io::Result<()> {
        let Some(path) = &self.charts_path else {
            return Ok(());
        };
        if crate::choice::held_back() {
            return Ok(());
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_string_pretty(&self.charts)?)?;
        fs::rename(temporary, path)
    }
}

impl Controller {
    pub(super) fn info(&self, id: &str) -> Option<&ValueInfo> {
        self.catalogue.iter().find(|info| info.id == id)
    }

    pub(super) fn reading(&self, id: &str) -> Option<f64> {
        self.reading_raw(id).map(|value| self.converted(id, value))
    }

    pub(super) fn readings(&self, id: &str) -> Vec<Option<f32>> {
        let Some(source) = Source::parse(id, &self.host_sensors, &self.host_sources) else {
            return vec![None; self.history.len()];
        };
        let (factor, offset) = self.conversions.get(id).copied().unwrap_or((1.0, 0.0));
        self.history
            .iter()
            .map(|moment| {
                source
                    .read(moment.status.as_ref(), &moment.host)
                    .map(|value| (value * factor + offset) as f32)
            })
            .collect()
    }

    fn data_global(&self) -> Option<crate::AppWindow> {
        self.window.upgrade()
    }

    pub(super) fn open_values(&mut self) {
        self.data.search.clear();
        self.data.toggled.clear();
        self.refresh_rows();
    }

    pub(super) fn search(&mut self, text: &str) {
        self.data.search = text.trim().to_lowercase();
        self.refresh_rows();
    }

    pub(super) fn toggle_folder(&mut self, key: &str) {
        if !self.data.search.is_empty() {
            return;
        }
        if !self.data.toggled.remove(key) {
            self.data.toggled.insert(key.to_string());
        }
        self.refresh_rows();
    }

    pub(super) fn refresh_rows(&mut self) {
        self.data.drives = self.health_rows();
        let search = &self.data.search;
        let mut rows = Vec::new();
        let mut current: Vec<&str> = Vec::new();
        let picking = self.override_picking();
        let mut first = std::collections::HashMap::new();
        let entries = self.catalogue.iter().chain(&self.data.drives);
        for (index, info) in entries.clone().enumerate() {
            for depth in 0..info.path.len() {
                first
                    .entry(info.path[..=depth].join(PATH_SEPARATOR))
                    .or_insert(index);
            }
        }
        let mut ordered: Vec<_> = entries.collect();
        ordered.sort_by_key(|info| {
            (0..info.path.len())
                .map(|depth| first[&info.path[..=depth].join(PATH_SEPARATOR)])
                .chain((info.path.len() == 1).then_some(usize::MAX))
                .collect::<Vec<_>>()
        });
        for info in ordered {
            if picking.is_some_and(|part| !self.override_can_follow(part, &info.id)) {
                continue;
            }
            let matches = search.is_empty()
                || info.name.to_lowercase().contains(search)
                || (info.id.starts_with("smart/") && "smart".contains(search))
                || info
                    .path
                    .iter()
                    .any(|folder| folder.to_lowercase().contains(search));
            if !matches {
                continue;
            }
            let mut visible = true;
            for (depth, folder) in info.path.iter().enumerate() {
                let key = info.path[..=depth].join(PATH_SEPARATOR);
                let open = !search.is_empty() || (depth == 0) != self.data.toggled.contains(&key);
                if current.get(depth) != Some(&folder.as_str()) {
                    current.truncate(depth);
                    current.push(folder);
                    if visible {
                        rows.push(ValueRow {
                            id: key.into(),
                            folder: true,
                            open,
                            depth: depth as i32,
                            name: folder.as_str().into(),
                            value: if depth == 2
                                && self.data.drives.iter().any(|v| {
                                    v.path == info.path
                                        && self
                                            .data
                                            .health
                                            .report(&v.id)
                                            .is_some_and(health::warning)
                                }) {
                                tr("Warning").into()
                            } else {
                                SharedString::new()
                            },
                            ..ValueRow::default()
                        });
                    }
                }
                visible &= open;
            }
            if visible {
                rows.push(ValueRow {
                    id: info.id.as_str().into(),
                    depth: info.path.len() as i32,
                    name: info.name.as_str().into(),
                    value: if info.id.starts_with("smart/") {
                        self.data
                            .health
                            .report(&info.id)
                            .map_or_else(|| tr("Unavailable"), health::status)
                    } else {
                        self.value_text(info, self.reading(&info.id))
                    }
                    .into(),
                    fan: (info.id.starts_with("octo/fan")
                        || super::aquaero::slot(&info.id)
                            .is_some_and(|slot| slot.starts_with("fan"))
                        || info.id.starts_with("host/quadro/") && info.id.contains("/fan"))
                        && info.id.ends_with("/speed"),
                    ..ValueRow::default()
                });
            }
        }
        sync(&self.data.rows, rows);
        self.refresh_tiles();
        self.refresh_source_panel();
    }

    fn refresh_tiles(&mut self) {
        let logs: Vec<Vec<String>> = self
            .data
            .logs
            .iter()
            .map(|state| state.log.values.clone())
            .collect();
        let exports: Vec<Vec<String>> = self
            .data
            .exports
            .iter()
            .map(|export| export.values.clone())
            .collect();
        let logs = logs.iter().map(|ids| self.source_tiles(ids)).collect();
        let exports = exports.iter().map(|ids| self.source_tiles(ids)).collect();
        self.data.log_tiles.show(logs);
        self.data.export_tiles.show(exports);
    }

    pub(super) fn select_value(&mut self, id: &str) {
        self.data.selected = Some(id.to_string());
        self.refresh_quick_view();
    }

    pub(super) fn quick_chart_resized(&mut self, width: f32, height: f32) {
        self.data.chart_plot = (width, height);
        self.refresh_quick_view();
    }

    pub(super) fn refresh_quick_view(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let data = window.global::<Data>();
        if let Some(info) = self
            .data
            .drives
            .iter()
            .find(|v| Some(&v.id) == self.data.selected.as_ref())
        {
            self.show_health(&data, info);
            return;
        }
        sync(&self.data.health.details, Vec::new());
        let Some(info) = self.data.selected.as_deref().and_then(|id| self.info(id)) else {
            data.set_selected(SharedString::new());
            data.set_quick_speed_scale(Default::default());
            return;
        };
        data.set_selected(info.id.as_str().into());
        data.set_selected_title(info.title.as_str().into());
        data.set_selected_value(self.value_text(info, self.reading(&info.id)).into());

        let (width, height) = self.data.chart_plot;
        if width < 2.0 || height < 2.0 {
            return;
        }
        let readings = self.readings(&info.id);
        let (lowest, highest) = readings
            .iter()
            .flatten()
            .fold((0f32, 0f32), |(low, high), &value| {
                (low.min(value), high.max(value))
            });
        let mut bottom = 0.0;
        let mut top = round_up(f64::from(highest)) as f32;
        let mut display = crate::SpeedDisplay::default();
        if self.speed_scale(&info.id).is_some() {
            let recent = if highest > 0.0 {
                top as i32
            } else {
                info.scale as i32
            };
            let device = info.id.starts_with("octo/") || info.id.starts_with("host/quadro/");
            let fallback = if let (Some(Source::Fan(fan, _)), Some(settings)) = (
                Source::parse(&info.id, &self.host_sensors, &self.host_sources),
                &self.shown,
            ) {
                settings.get(coldplate_proto::octo::Setting::ChartMaximumSpeed(fan))
            } else if device {
                info.scale as i32
            } else {
                recent
            };
            let scale = self.speed_display(&info.id, fallback);
            top = scale.top.max(1) as f32;
            if !device {
                display = scale;
            }
        } else if lowest < 0.0 {
            bottom = -round_up(f64::from((-lowest).max(highest))) as f32;
            top = if highest > 0.0 { -bottom } else { 0.0 };
        }
        data.set_quick_speed_scale(display);
        let span = top - bottom;
        let drawn = chart::history(
            readings
                .into_iter()
                .map(|reading| reading.map(|value| value - bottom)),
            span,
            width,
            height,
            VISIBLE_SAMPLES,
        );
        data.set_chart(ChartData {
            area: drawn.area.into(),
            line: drawn.line.into(),
            line2: SharedString::new(),
            width,
            height,
            pan_max: drawn.pan_max,
        });
        let decimals = if bottom < 0.0 || span < 10.0 {
            2
        } else {
            info.decimals.min(1)
        };
        let ticks = (0..=4)
            .map(|step| AxisTick {
                position: step as f32 / 4.0,
                text: format!("{:.*}", decimals, top - span * step as f32 / 4.0).into(),
            })
            .collect();
        sync(&self.data.chart_ticks, ticks);
    }

    pub(super) fn logs_arrived(&mut self, logs: Vec<LogState>, csv: bool) {
        self.data.csv.available = csv;
        self.data.logs = logs;
        self.refresh_logs();
        let demo = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<crate::App>().get_demo());
        if demo && !self.data.demo_chart && self.data.chart.series.is_empty() {
            self.data.demo_chart = true;
            let Some(log) = self.data.logs.first().map(|state| state.log.id.clone()) else {
                return;
            };
            self.add_series(&log, self.values_of(0), Query::default());
            let name = self.data.logs[0].log.name.clone();
            if self.data.charts.iter().all(|saved| saved.name != name) {
                self.data
                    .charts
                    .push(SavedChart::new(name, &self.data.chart));
                self.charts_changed();
            }
        }
    }

    pub(super) fn refresh_logs(&mut self) {
        self.refresh_rows();
        let cards = self
            .data
            .logs
            .iter()
            .enumerate()
            .map(|(index, state)| {
                let log = &state.log;
                let interval = u64::from(log.interval);
                let keep = self.keep_time(log);
                LogCard {
                    name: log.name.as_str().into(),
                    active: log.active,
                    interval: duration_text(interval).into(),
                    interval_choice: preset_at(&INTERVALS, interval),
                    deletes: log.keep_seconds > 0,
                    keep: duration_text(keep).into(),
                    keep_choice: preset_at(&KEEP, keep),
                    note: log_note(state).into(),
                    can_duplicate: self.data.logs.len() < MOST_OF_A_KIND,
                    can_export: self.data.csv.available,
                    exports: self.data.csv.is_open_for(&log.id),
                    tiles: self.data.log_tiles.of(index),
                }
            })
            .collect();
        sync(&self.data.log_cards, cards);
        splice_props(&self.data.csv_form, self.data.csv.rows());
        self.refresh_lines();
        self.refresh_sources();
    }

    pub(super) fn refresh_card_texts(&self) {
        if let Some(window) = self.window.upgrade() {
            card_texts(&window.global::<Data>());
        }
    }

    fn keep_time(&self, log: &LogSet) -> u64 {
        if log.keep_seconds > 0 {
            log.keep_seconds
        } else {
            self.data.keep_later.get(&log.id).copied().unwrap_or(DAY)
        }
    }

    pub(super) fn send_logs(&mut self) {
        let logs = self
            .data
            .logs
            .iter()
            .map(|state| state.log.clone())
            .collect();
        self.send(Request::SetLogs { logs }, Awaiting::Other);
        self.refresh_logs();
    }

    pub(super) fn add_log(&mut self) {
        // i18n: the name a new log gets; {0} is a number
        let name = trf("Log {0}", &[&(self.data.logs.len() + 1)]);
        self.insert_log(
            LogSet {
                name,
                ..LogSet::default()
            },
            None,
        );
    }

    fn duplicate_log(&mut self, index: usize) {
        if self.data.logs.len() >= MOST_OF_A_KIND {
            return;
        }
        let mut copy = self.data.logs[index].log.clone();
        let keep = self.data.keep_later.get(&copy.id).copied();
        let names: Vec<_> = self
            .data
            .logs
            .iter()
            .map(|state| state.log.name.as_str())
            .collect();
        // Leave room for the dash and number that distinguish repeated copies.
        let room = MOST_NAME_LEN - 1 - MOST_OF_A_KIND.to_string().len();
        // i18n: {0} is the name of the data log being duplicated
        let name: String = trf("Copy of {0}", &[&copy.name])
            .chars()
            .take(room)
            .collect();
        copy.name = free_id(name.trim_end(), &names);
        self.insert_log(copy, keep);
    }

    fn insert_log(&mut self, mut log: LogSet, keep: Option<u64>) {
        let taken: Vec<&str> = self
            .data
            .logs
            .iter()
            .map(|state| state.log.id.as_str())
            .chain(self.data.dropped_logs.iter().map(String::as_str))
            .collect();
        log.id = free_id("log", &taken);
        if let Some(keep) = keep {
            self.data.keep_later.insert(log.id.clone(), keep);
        }
        self.data.logs.push(LogState {
            log,
            since: None,
            logged: Vec::new(),
        });
        if let Some(window) = self.data_global() {
            let data = window.global::<Data>();
            data.set_logs_added(data.get_logs_added().wrapping_add(1));
        }
        self.send_logs();
    }

    pub(super) fn ask_to_delete(&mut self, deletion: Deletion, question: &str) {
        self.data.deleting = Some(deletion);
        if let Some(window) = self.window.upgrade() {
            window.global::<Data>().set_question(question.into());
        }
    }

    pub(super) fn delete_log(&mut self, index: i32) {
        let Some(state) = card(&self.data.logs, index) else {
            return;
        };
        let log = &state.log;
        // i18n: asked before deleting; {0} is the name of a data log
        let question = trf(
            "The log {0} and all its readings are deleted for good. Delete them?",
            &[&log.name],
        );
        self.ask_to_delete(Deletion::Log(log.id.clone()), &question);
    }

    fn drop_log(&mut self, index: usize) {
        let dropped = self.data.logs.remove(index);
        self.data.keep_later.remove(&dropped.log.id);
        self.data.dropped_logs.push(dropped.log.id);
        self.send_logs();
    }

    pub(super) fn clear_log(&mut self, index: i32) {
        let Some(state) = card(&self.data.logs, index) else {
            return;
        };
        let log = &state.log;
        // i18n: asked before deleting; {0} is the name of a data log
        let question = trf(
            "All readings of the log {0} are deleted for good. Delete them?",
            &[&log.name],
        );
        self.ask_to_delete(Deletion::Readings(log.id.clone()), &question);
    }

    pub(super) fn set_log_setting(&mut self, index: i32, key: &str, text: &str) {
        let Some(index) = place(&self.data.logs, index) else {
            return;
        };
        if key.starts_with("csv-") {
            self.csv_setting(index, key, text);
            return;
        }
        if key == "duplicate" {
            self.duplicate_log(index);
            return;
        }
        let time = match key {
            "interval" => {
                let (shortest, longest) = LOG_INTERVAL;
                self.time_set(text, &INTERVALS, (shortest.into(), longest.into()))
            }
            "keep" => self.time_set(text, &KEEP, LOG_KEEP),
            _ => None,
        };
        if key == "keep" {
            self.data.keep_refused = time.is_none().then(Instant::now);
        }
        if time.is_none() && matches!(key, "interval" | "keep") {
            return;
        }
        let refused = self.data.keep_refused.take();
        if key == "delete"
            && text == "1"
            && refused.is_some_and(|at| at.elapsed() < REFUSED_WITH_CLICK)
        {
            self.refresh_logs();
            return;
        }
        let keep = self.keep_time(&self.data.logs[index].log);
        let log = &mut self.data.logs[index].log;
        match key {
            "name" => {
                let name: String = text.trim().chars().take(MOST_NAME_LEN).collect();
                if name.is_empty() {
                    return;
                }
                log.name = name;
            }
            "active" => log.active = text == "1",
            "interval" => {
                if let Some(seconds) = time {
                    log.interval = seconds as u32;
                }
            }
            "delete" => {
                log.keep_seconds = if text == "1" { keep } else { 0 };
                self.data.keep_later.insert(log.id.clone(), keep);
            }
            "keep" => {
                let seconds = time.unwrap_or(keep);
                if log.keep_seconds == 0 {
                    self.data.keep_later.insert(log.id.clone(), seconds);
                    self.refresh_logs();
                    return;
                }
                log.keep_seconds = seconds;
            }
            _ => return,
        }
        self.send_logs();
    }

    fn chosen_card(&self) -> i32 {
        self.window
            .upgrade()
            .map_or(-1, |window| window.global::<Data>().get_card())
    }

    pub(super) fn chosen_log(&self) -> Option<&LogSet> {
        card(&self.data.logs, self.chosen_card()).map(|state| &state.log)
    }

    pub(super) fn export_sources(&self) -> Vec<String> {
        card(&self.data.exports, self.chosen_card())
            .map(|export| export.values.clone())
            .unwrap_or_default()
    }

    pub(super) fn remove_logged(&mut self, index: i32, id: &str) {
        let Some(index) = place(&self.data.logs, index) else {
            return;
        };
        self.data.logs[index].log.values.retain(|value| value != id);
        self.send_logs();
    }

    fn values_of(&self, log: usize) -> Vec<String> {
        let Some(state) = self.data.logs.get(log) else {
            return Vec::new();
        };
        let mut ids = state.log.values.clone();
        for id in &state.logged {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids
    }

    fn title_of(&self, id: &str) -> String {
        self.info(id)
            .map_or_else(|| id.to_string(), |info| info.title.clone())
    }

    fn known_title(&self, id: &str) -> String {
        self.info(id)
            .map_or_else(String::new, |info| info.title.clone())
    }

    fn series_title<'a>(series: &'a Series, info: Option<&'a ValueInfo>) -> &'a str {
        if let Some(info) = info
            && (series.name.is_empty()
                || series.follow_source.unwrap_or_else(|| {
                    coldplate_engine::aquaero::was_reading_title(info, &series.name)
                }))
        {
            return &info.title;
        }
        if series.name.is_empty() {
            &series.value
        } else {
            &series.name
        }
    }

    fn series_name(&self, series: &Series) -> String {
        Self::series_title(series, self.info(&series.value)).to_owned()
    }

    fn series_label<'a>(
        &'a self,
        series: &'a Series,
        info: Option<&'a ValueInfo>,
    ) -> logchart::Label<'a> {
        self.chart_label(&series.value, Self::series_title(series, info), info)
    }

    fn chart_label<'a>(
        &'a self,
        id: &'a str,
        saved: &'a str,
        info: Option<&'a ValueInfo>,
    ) -> logchart::Label<'a> {
        if let Some(info) = info
            && (saved.is_empty() || saved == info.title)
            && let Some(code) = self.reading_code(id)
        {
            return logchart::Label {
                name: &info.name,
                code: Some(code),
            };
        }
        let name = if saved.is_empty() {
            info.map_or(id, |info| info.title.as_str())
        } else {
            saved
        };
        logchart::Label { name, code: None }
    }

    fn log_named(&self, id: &str) -> Option<&LogState> {
        self.data.logs.iter().find(|state| state.log.id == id)
    }

    fn selected_source(&self) -> Option<(usize, String)> {
        let (log, value) = self.data.source.as_ref()?;
        let log = self
            .data
            .logs
            .iter()
            .position(|state| &state.log.id == log)?;
        self.values_of(log)
            .contains(value)
            .then(|| (log, value.clone()))
    }

    fn log_tree(&self) -> Vec<(usize, Option<String>)> {
        let mut rows = Vec::new();
        for (log, state) in self.data.logs.iter().enumerate() {
            rows.push((log, None));
            if !self.data.folded_logs.contains(&state.log.id) {
                rows.extend(self.values_of(log).into_iter().map(|id| (log, Some(id))));
            }
        }
        rows
    }

    pub(super) fn source_chosen(&mut self, index: i32) {
        let rows = self.log_tree();
        let Some((log, value)) = card(&rows, index) else {
            return;
        };
        let log = self.data.logs[*log].log.id.clone();
        if let Some(value) = value {
            self.data.source = Some((log, value.clone()));
            self.source_selected();
            return;
        }
        if !self.data.folded_logs.remove(&log) {
            // A value that is out of sight must not stay the one the buttons act on.
            if self.data.source.as_ref().is_some_and(|(of, _)| *of == log) {
                self.data.source = None;
                self.data.held = None;
            }
            self.data.folded_logs.insert(log);
        }
        self.refresh_sources();
    }

    pub(super) fn source_selected(&mut self) {
        self.data.held = None;
        if let Some((log, value)) = self.selected_source() {
            self.data.held_query = self.data.held_query.wrapping_add(1);
            let request = Request::DescribeLogValue {
                query: self.data.held_query,
                log: self.data.logs[log].log.id.clone(),
                value,
            };
            self.send(request, Awaiting::Other);
        }
        self.refresh_sources();
    }

    pub(super) fn log_value_arrived(
        &mut self,
        query: u32,
        first: Option<u64>,
        last: Option<u64>,
        count: u64,
    ) {
        if query != self.data.held_query {
            return;
        }
        self.data.held = Some((first, last, count));
        if let (Query::Between { .. }, Some(first), Some(last)) =
            (self.data.source_query, first, last)
        {
            self.data.source_query = Query::Between {
                from: first,
                to: last,
            };
        }
        self.refresh_sources();
    }

    /// The row of a log checks or clears all of its values.
    pub(super) fn check_source(&mut self, index: i32) {
        let rows = self.log_tree();
        let Some((log, value)) = card(&rows, index) else {
            return;
        };
        let id = self.data.logs[*log].log.id.clone();
        let values = match value {
            Some(value) => vec![value.clone()],
            None => self.values_of(*log),
        };
        let keys = values.into_iter().map(|value| (id.clone(), value));
        let keys: Vec<(String, String)> = keys.collect();
        let checked = &mut self.data.checked_sources;
        if keys.iter().all(|key| checked.contains(key)) {
            checked.retain(|key| !keys.contains(key));
        } else {
            checked.extend(keys);
        }
        self.refresh_sources();
    }

    fn checked_values(&self) -> Vec<(String, Vec<String>)> {
        let checked = |(log, state): (usize, &LogState)| {
            let id = state.log.id.clone();
            let mut values = self.values_of(log);
            values.retain(|value| {
                self.data
                    .checked_sources
                    .contains(&(id.clone(), value.clone()))
            });
            (id, values)
        };
        let logs = self.data.logs.iter().enumerate().map(checked);
        logs.filter(|(_, values)| !values.is_empty()).collect()
    }

    pub(super) fn chart_checked(&mut self, new: bool) {
        let query = self.data.source_query;
        let mut logs = self.checked_values();
        if !new {
            for (log, values) in &mut logs {
                values.retain(|value| {
                    !self
                        .data
                        .chart
                        .series
                        .iter()
                        .any(|line| line.log == *log && line.value == *value && line.query == query)
                });
            }
        }
        if logs.iter().all(|(_, values)| values.is_empty()) {
            self.problem(&tr(
                "These values are already on the chart for this time range.",
            ));
            return;
        }
        if new {
            self.data.chart = Chart::default();
            self.data.asked.clear();
            self.data.read.clear();
            self.data.view = View::default();
            self.data.named = false;
            self.refresh_chart_name();
        }
        if self.data.chart.series.is_empty() {
            self.data.chart.setup.stacked = true;
            self.data.chart.setup.legend_at.outside = true;
        }
        for (log, values) in logs {
            self.add_series(&log, values, query);
        }
    }

    pub(super) fn refresh_sources(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let data = window.global::<Data>();
        let chosen = self.selected_source();
        let entries = self.log_tree();
        let checked = self.checked_values();
        let place = entries.iter().position(|(log, value)| {
            chosen
                .as_ref()
                .is_some_and(|(at, id)| at == log && Some(id) == value.as_ref())
        });
        let rows = entries
            .iter()
            .map(|(place, value)| {
                let log = &self.data.logs[*place].log;
                let Some(id) = value else {
                    let count = checked
                        .iter()
                        .find(|(id, _)| *id == log.id)
                        .map_or(0, |(_, values)| values.len());
                    return LogSource {
                        log: true,
                        checked: count > 0 && count == self.values_of(*place).len(),
                        open: !self.data.folded_logs.contains(&log.id),
                        name: log.name.as_str().into(),
                        ..LogSource::default()
                    };
                };
                let info = self.info(id);
                LogSource {
                    checked: self
                        .data
                        .checked_sources
                        .contains(&(log.id.clone(), id.clone())),
                    name: self.chart_label(id, "", info).text().into(),
                    detail: info
                        .map_or_else(|| id.clone(), |info| info.path.join(" / "))
                        .into(),
                    ..LogSource::default()
                }
            })
            .collect();
        sync(&self.data.sources, rows);
        let count = checked
            .iter()
            .map(|(_, values)| values.len())
            .sum::<usize>();
        data.set_checked_sources(count as i32);
        data.set_source(self.source_detail(chosen.as_ref()));
        data.set_selected_source(if chosen.is_some() {
            place.map_or(i32::MAX, |place| place as i32)
        } else {
            -1
        });
    }

    /// Only the days the source has readings of can be chosen.
    pub(super) fn turn_calendar(&mut self, end: &str, by: i32) {
        use chrono::Datelike as _;

        let (Some(window), Query::Between { from, to }) =
            (self.window.upgrade(), self.data.source_query)
        else {
            return;
        };
        let Some(chosen) = local(if end == "from" { from } else { to }).map(|t| t.date_naive())
        else {
            return;
        };
        let months = chrono::Months::new(by.unsigned_abs());
        let month = if by == 0 {
            chosen.with_day(1)
        } else if by < 0 {
            self.data.month.checked_sub_months(months)
        } else {
            self.data.month.checked_add_months(months)
        };
        let Some(month) = month else {
            return;
        };
        self.data.month = month;
        let day_of = |moment: Option<u64>| moment.and_then(local).map(|time| time.date_naive());
        let (first, last) = self.data.held.map_or((None, None), |(first, last, _)| {
            (day_of(first), day_of(last))
        });
        let before = i64::from(month.weekday().num_days_from_monday());
        let days: Vec<CalendarDay> = (0..42)
            .filter_map(|place| month.checked_add_signed(chrono::TimeDelta::days(place - before)))
            .map(|day| CalendarDay {
                text: day.day().to_string().into(),
                date: day.to_string().into(),
                ready: day.month() == month.month()
                    && first.is_none_or(|first| first <= day)
                    && last.is_none_or(|last| day <= last),
                chosen: day == chosen,
            })
            .collect();
        let names = super::WEEKDAYS.map(|name| {
            let name: String = tr_static(name).chars().take(2).collect();
            SharedString::from(name)
        });
        let data = window.global::<Data>();
        data.set_calendar_title(month.format("%Y-%m").to_string().into());
        data.set_calendar_weekdays(ModelRc::from(names.as_slice()));
        data.set_calendar_days(ModelRc::from(days.as_slice()));
    }

    fn source_detail(&self, chosen: Option<&(usize, String)>) -> LogSourceDetail {
        let mut detail = LogSourceDetail {
            latest_choice: -1,
            ..LogSourceDetail::default()
        };
        if let Some((log, value)) = chosen {
            detail.name = self.title_of(value).into();
            let log = &self.data.logs[*log].log.name;
            let device = self.info(value).and_then(|info| info.path.first());
            detail.device = device
                .map_or_else(|| log.clone(), |device| format!("{log} · {device}"))
                .into();
            match self.data.held {
                None => detail.period = tr("Reading the log…").into(),
                Some((Some(first), Some(last), count)) => {
                    let year = |moment| local(moment).map(|time| time.format("%Y").to_string());
                    let [from, to] = [first, last].map(|moment| {
                        if year(first) == year(last) {
                            time_label(moment, true)
                        } else {
                            moment_text(moment)
                        }
                    });
                    // i18n: the first and the last time a value was logged, dates with a time of day
                    detail.period = trf("Available period: {0} – {1}", &[&from, &to]).into();
                    // i18n: {0} is how many readings of a value a log holds
                    detail.count = trf("Data count: {0}", &[&count]).into();
                }
                Some(_) => detail.period = tr("Nothing of it has been logged yet.").into(),
            }
        }
        match self.data.source_query {
            Query::Latest { seconds } => {
                let place = logchart::LATEST
                    .iter()
                    .position(|(span, _)| *span == seconds);
                detail.latest_choice = place.map_or(-1, |place| place as i32);
                detail.latest = if seconds == 0 {
                    latest_chip(logchart::LATEST.len() - 1).into()
                } else {
                    duration_text(seconds).into()
                };
            }
            Query::Between { from, to } => {
                detail.between = true;
                (detail.from_clock, detail.to_clock) = (clock_of(from), clock_of(to));
                let parts = |moment: u64| {
                    let text = moment_text(moment);
                    let (date, time) = text.split_once(' ').unwrap_or_default();
                    (date.into(), time.into())
                };
                (detail.from_date, detail.from_time) = parts(from);
                (detail.to_date, detail.to_time) = parts(to);
            }
        }
        detail
    }

    pub(super) fn set_source_setting(&mut self, key: &str, text: &str) {
        let selected = self.selected_source();
        let held = self.data.held.unwrap_or_default();
        let current = self.data.source_query;
        match key {
            "kind" => {
                self.data.source_query = if text == "1" {
                    let end = now();
                    let (from, to) = match current {
                        Query::Between { .. } => return,
                        Query::Latest { .. } => (
                            held.0.unwrap_or(end.saturating_sub(3600)),
                            held.1.unwrap_or(end),
                        ),
                    };
                    Query::Between { from, to }
                } else {
                    Query::default()
                };
            }
            "latest" => {
                let place = match text.strip_prefix('#') {
                    Some(place) => place.parse::<usize>().ok(),
                    None => (0..logchart::LATEST.len()).find(|&at| latest_chip(at) == text.trim()),
                };
                let preset = place.and_then(|place| logchart::LATEST.get(place));
                let seconds = match preset {
                    Some((seconds, _)) => Some(*seconds),
                    None => self.time_set(text, &[], (1, LONGEST * 10)),
                };
                if let Some(seconds) = seconds {
                    self.data.source_query = Query::Latest { seconds };
                }
            }
            "from-date" | "from-time" | "to-date" | "to-time" => {
                let Query::Between { from, to } = current else {
                    return;
                };
                let (end, part) = key.split_once('-').unwrap_or_default();
                let before = moment_text(if end == "from" { from } else { to });
                let (date, time) = before.split_once(' ').unwrap_or_default();
                let typed = if part == "date" {
                    format!("{} {time}", text.trim())
                } else {
                    format!("{date} {}", text.trim())
                };
                let Some(moment) = moment_of(&typed) else {
                    self.problem(&tr(
                        "This date or time cannot be read, so the old one stays. Write them such as 2026-11-26 and 18:28.",
                    ));
                    self.refresh_sources();
                    return;
                };
                self.data.source_query = if end == "from" {
                    Query::Between { from: moment, to }
                } else {
                    Query::Between { from, to: moment }
                };
            }
            "add" => {
                let Some((log, value)) = selected else { return };
                let id = self.data.logs[log].log.id.clone();
                self.add_series(&id, vec![value], current);
                return;
            }
            "delete" => {
                let Some((log, value)) = selected else { return };
                let (from, to) = self.source_stretch();
                let log = &self.data.logs[log].log;
                // i18n: asked before deleting: {0} is the name of a value, {1} the name of its log, {2} and {3} are dates with a time of day
                let question = trf(
                    "The readings of {0} in the log {1} from {2} to {3} are deleted for good; the other values of the log stay. Delete them?",
                    &[
                        &self.title_of(&value),
                        &log.name,
                        &moment_text(from),
                        &moment_text(to),
                    ],
                );
                let log = log.id.clone();
                let stretch = Deletion::Stretch {
                    log,
                    value,
                    from,
                    to,
                };
                self.ask_to_delete(stretch, &question);
                return;
            }
            _ => {}
        }
        self.refresh_sources();
    }

    fn source_stretch(&self) -> (u64, u64) {
        match self.data.source_query {
            Query::Latest { seconds: 0 } => (0, now()),
            query => query.stretch(now(), None),
        }
    }

    pub fn source_file_name(&self) -> Option<String> {
        let (_, value) = self.selected_source()?;
        let title: String = self
            .title_of(&value)
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        let title = title.trim_matches('-');
        let ending = if self.file_layout().is_own() {
            "csv"
        } else {
            "xml"
        };
        Some(if title.is_empty() {
            format!("coldplate-log.{ending}")
        } else {
            format!("coldplate-{title}.{ending}")
        })
    }

    pub fn file_layout(&self) -> Layout {
        self.data.csv.layout
    }

    // Capture what is shown before opening the file dialog.
    pub fn prepare_chart_export(&self) -> impl FnOnce(&mut Controller, PathBuf) + use<> {
        let now = now();
        let series = self
            .data
            .chart
            .series
            .iter()
            .filter_map(|series| {
                let since = self.log_named(&series.log)?.since;
                let stretch = series.query.stretch(now, since);
                Some(self.chart_series(
                    &series.log,
                    &series.value,
                    self.series_name(series),
                    stretch,
                ))
            })
            .collect();
        let name = self.data.chart.setup.title.clone();
        move |controller: &mut Controller, path: PathBuf| {
            controller.export_chart(path, name, series);
        }
    }

    fn chart_series(
        &self,
        log: &str,
        value: &str,
        name: String,
        (from, to): (u64, u64),
    ) -> ChartSeries {
        let (factor, offset) = self.conversions.get(value).copied().unwrap_or((1.0, 0.0));
        ChartSeries {
            log: log.to_string(),
            value: value.to_string(),
            name,
            unit: self
                .info(value)
                .map_or_else(String::new, |info| info.unit.to_string()),
            from,
            to,
            factor,
            offset,
        }
    }

    fn export_chart(&mut self, path: PathBuf, name: String, series: Vec<ChartSeries>) {
        let awaiting = Awaiting::LogExport(path.clone());
        let request = Request::ExportChart {
            format: LogFile::of_name(&path.to_string_lossy()),
            path,
            name,
            comma: crate::region::decimal_comma(),
            series,
        };
        self.send(request, awaiting);
    }

    // Capture what is chosen before opening the file dialog.
    pub fn prepare_source_export(&self) -> Option<impl FnOnce(&mut Controller, PathBuf) + use<>> {
        let (log, value) = self.selected_source()?;
        let log = self.data.logs[log].log.id.clone();
        let series = self.chart_series(&log, &value, self.title_of(&value), self.source_stretch());
        let (time, layout) = (self.data.csv.time, self.file_layout());
        Some(move |controller: &mut Controller, path: PathBuf| {
            if !layout.is_own() {
                return controller.export_chart(path, series.name.clone(), vec![series]);
            }
            let awaiting = Awaiting::LogExport(path.clone());
            let request = Request::ExportLogData {
                time,
                log: series.log,
                value: series.value,
                from: series.from,
                to: series.to,
                format: LogFile::of_name(&path.to_string_lossy()),
                path,
                name: series.name,
                unit: series.unit,
                factor: series.factor,
                offset: series.offset,
            };
            controller.send(request, awaiting);
        })
    }

    /// A long export stays in sight until it is done.
    pub(super) fn source_exporting(&mut self, path: PathBuf) {
        self.data.exporting.push(path);
        self.show_exporting();
    }

    pub(super) fn no_source_exporting(&mut self) {
        self.data.exporting.clear();
        self.show_exporting();
    }

    fn show_exporting(&self) {
        let text = self.data.exporting.last().map_or_else(String::new, |path| {
            crate::screenshot::shown(path).display().to_string()
        });
        if let Some(window) = self.window.upgrade() {
            window.global::<crate::App>().set_exporting(text.into());
        }
    }

    pub(super) fn source_exported(&mut self, path: &std::path::Path, problem: Option<String>) {
        self.data.exporting.retain(|running| running != path);
        self.show_exporting();
        let path = crate::screenshot::shown(path);
        match problem {
            None => self.show_notice(super::settings::NOTICE_EXPORTED, &path),
            Some(problem) => {
                self.problem(&trf("Cannot write {0}: {1}", &[&path.display(), &problem]));
            }
        }
    }

    pub(super) fn answer(&mut self, yes: bool) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Data>().set_question(SharedString::new());
        }
        let (log, value, from, to) = match self.data.deleting.take().filter(|_| yes) {
            None => return,
            Some(Deletion::Item(kind, host)) => {
                if self.deletable(kind).is_some_and(|(_, now)| now == host) {
                    self.drop_item(kind);
                }
                return;
            }
            Some(Deletion::Profile(name)) => return self.set_profile_setting("remove", &name),
            Some(Deletion::Octo { serial, review }) => return self.delete_octo(serial, review),
            Some(Deletion::Log(id)) => {
                if let Some(index) = self.data.logs.iter().position(|state| state.log.id == id) {
                    self.drop_log(index);
                }
                return;
            }
            Some(Deletion::Readings(log)) => {
                self.send(Request::ClearLog { log }, Awaiting::Other);
                self.query_log();
                self.source_selected();
                return;
            }
            Some(Deletion::Stretch {
                log,
                value,
                from,
                to,
            }) => (log, value, from, to),
        };
        self.send(
            Request::DeleteLogData {
                log: log.clone(),
                value: value.clone(),
                from,
                to,
            },
            Awaiting::Other,
        );
        self.data.source = None;
        self.refresh_sources();
        let again: Vec<usize> = (0..self.data.chart.series.len())
            .filter(|&index| {
                let series = &self.data.chart.series[index];
                series.log == log && series.value == value
            })
            .collect();
        self.query_lines(again);
    }

    fn add_series(&mut self, log: &str, values: Vec<String>, query: Query) {
        let start = self.data.chart.series.len();
        for value in values {
            self.data.chart.series.push(Series {
                log: log.to_string(),
                name: self.known_title(&value),
                follow_source: super::aquaero::slot(&value).map(|_| true),
                value,
                query,
                ..Series::default()
            });
            self.data.read.push(None);
        }
        let end = self.data.chart.series.len();
        if let Some(window) = self.window.upgrade() {
            window.global::<Data>().set_selected_line(end as i32 - 1);
        }
        self.query_lines(start..end);
        self.refresh_lines();
    }

    fn same_stretch(
        &self,
        series: &[Series],
        lines: impl IntoIterator<Item = usize>,
        now: u64,
    ) -> Vec<LogGroup> {
        let mut groups: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for line in lines {
            let Some(series) = series.get(line) else {
                continue;
            };
            let Some(state) = self.log_named(&series.log) else {
                continue;
            };
            let (from, to) = series.query.stretch(now, state.since);
            groups
                .entry((series.log.clone(), from, to))
                .or_default()
                .push(line);
        }
        // A log can still hold old columns in addition to its 256 current ones.
        let mut requests = Vec::new();
        for (key, lines) in groups {
            for chunk in lines.chunks(256) {
                requests.push((key.clone(), chunk.to_vec()));
            }
        }
        requests
    }

    fn query_lines(&mut self, lines: impl IntoIterator<Item = usize>) {
        let groups = self.same_stretch(&self.data.chart.series, lines, now());
        for ((log, from, to), lines) in groups {
            let interval = self
                .log_named(&log)
                .map_or(1, |state| u64::from(state.log.interval.max(1)));
            let written = u32::try_from((to - from) / interval).unwrap_or(u32::MAX);
            let points = (self.data.canvas.0 as u32)
                .clamp(200, 2000)
                .min(written.max(2));
            let values = lines
                .iter()
                .map(|&line| self.data.chart.series[line].value.clone())
                .collect();
            self.data.query = (self.data.query + 1) % PAGE_QUERIES;
            let query = self.data.query;
            let asked = &mut self.data.asked;
            let before: Vec<u32> = lines
                .into_iter()
                .enumerate()
                .filter_map(|(place, line)| asked.insert(line, (query, place)))
                .map(|(before, _)| before)
                .collect();
            let replaces = before
                .into_iter()
                .find(|before| asked.values().all(|(asked, _)| asked != before));
            let request = Request::QueryLog {
                query,
                log,
                values,
                from,
                to,
                points,
                replaces,
            };
            self.send(request, Awaiting::Query(query));
        }
    }

    pub(super) fn forget_queries(&mut self) {
        self.data.page_queries.clear();
        self.data.asked.clear();
    }

    pub(super) fn query_refused(&mut self, query: u32) {
        self.data.page_queries.remove(&query);
        self.data.asked.retain(|_, (asked, _)| *asked != query);
    }

    pub(super) fn query_log(&mut self) {
        self.query_lines(0..self.data.chart.series.len());
    }

    pub(super) fn units_changed(&mut self) {
        self.data.page_data.clear();
        self.data.read = vec![None; self.data.chart.series.len()];
        self.data.view = View::default();
        self.query_log();
    }

    pub(super) fn log_data_arrived(&mut self, query: u32, mut series: Vec<LogSeries>) {
        for one in &mut series {
            if let Some(&(factor, offset)) = self.conversions.get(&one.value) {
                if let Some(statistics) = &mut one.statistics {
                    for value in statistics.iter_mut() {
                        *value = *value * factor + offset;
                    }
                    if factor < 0.0 {
                        statistics.swap(0, 1);
                    }
                }
                for value in one.values.iter_mut().flatten() {
                    *value = (f64::from(*value) * factor + offset) as f32;
                }
            }
        }
        if let Some((chart, lines)) = self.data.page_queries.remove(&query) {
            if let Some((_, read)) = self.data.page_data.get_mut(&chart) {
                let mut series = series.into_iter();
                for line in lines {
                    let one = series.next();
                    if let Some(slot) = read.get_mut(line) {
                        *slot = one;
                    }
                }
            }
            self.refresh_elements();
            return;
        }
        let data = &mut self.data;
        let waiting = data.asked.len();
        data.asked.retain(|&line, &mut (asked, place)| {
            if asked != query {
                return true;
            }
            if let Some(slot) = data.read.get_mut(line) {
                *slot = series.get(place).cloned();
            }
            false
        });
        if data.asked.len() < waiting {
            self.refresh_lines();
        }
    }

    pub(super) fn log_chart_resized(&mut self, width: f32, height: f32) {
        self.data.canvas = (width, height);
        self.refresh_lines();
    }

    fn line_colour(&self, index: usize, series: &Series, dark: bool) -> Colour {
        let colours = if dark {
            LINE_COLOURS
        } else {
            LIGHT_LINE_COLOURS
        };
        series
            .colour
            .unwrap_or(Colour::rgb(colours[index % colours.len()]))
    }

    fn analysis_ink(&self) -> Ink {
        if self.dark() {
            Ink {
                ground: None,
                text: Colour::rgb(0xE9_EFF5),
                dim: Colour::rgb(0x8D_9CAB),
                grid: Colour::rgb(0x26_323E),
                minor_grid: Colour::rgb(0x1A_232C),
                axis: Colour::rgb(0x5C_6D7E),
                legend: Colour(0xE61B_2530),
                legend_edge: Colour::rgb(0x31_3845),
                mark: Colour::rgb(0xE0_A020),
                on_mark: Colour::rgb(0x0B_1016),
            }
        } else {
            Ink {
                ground: None,
                text: Colour::rgb(0x17_212B),
                dim: Colour::rgb(0x53_6170),
                grid: Colour::rgb(0xD9_DFE5),
                minor_grid: Colour::rgb(0xEC_EFF2),
                axis: Colour::rgb(0x7C_8A98),
                legend: Colour(0xEEFF_FFFF),
                legend_edge: Colour::rgb(0xC9_D1D9),
                mark: Colour::rgb(0xB0_6F00),
                on_mark: Colour::WHITE,
            }
        }
    }

    fn chart_figure(
        &self,
        chart: &Chart,
        read: &[Option<LogSeries>],
        view: &View,
        ask: (f32, f32, Ink, Option<f64>, bool),
        dark: bool,
    ) -> Figure {
        let (width, height, ink, pointer, note_texts) = ask;
        let end = now();
        let mut empty: Option<(f64, f64)> = None;
        let colours: Vec<Colour> = chart
            .series
            .iter()
            .enumerate()
            .map(|(index, series)| self.line_colour(index, series, dark))
            .collect();
        let lines: Vec<Line> = chart
            .series
            .iter()
            .enumerate()
            .filter(|(_, series)| !series.hidden)
            .map(|(index, series)| {
                let info = self.info(&series.value);
                let state = self.log_named(&series.log);
                let (from, to) = series
                    .query
                    .stretch(end, state.and_then(|state| state.since));
                empty = Some(empty.map_or((from as f64, to as f64), |(a, b)| {
                    (a.min(from as f64), b.max(to as f64))
                }));
                Line {
                    series,
                    label: self.series_label(series, info),
                    data: read.get(index).and_then(Option::as_ref),
                    unit: info.map_or("", |info| info.unit),
                    decimals: info.map_or(2, |info| info.decimals),
                    colour: colours[index],
                    interval: state.map_or(1, |state| state.log.interval),
                }
            })
            .collect();
        let empty = empty.unwrap_or(((end - 3600) as f64, end as f64));
        logchart::figure(
            &chart.setup,
            &lines,
            &chart.marks,
            &Ask {
                view,
                size: (width, height),
                ink,
                pointer,
                empty_time: empty,
                note_texts,
            },
        )
    }

    pub(super) fn refresh_lines(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let data = window.global::<Data>();
        let (width, height) = self.data.canvas;
        let dark = self.dark();
        let figure = self.chart_figure(
            &self.data.chart,
            &self.data.read,
            &self.data.view,
            (
                width.max(1.0),
                height.max(1.0),
                self.analysis_ink(),
                self.pointer_time(),
                false,
            ),
            dark,
        );
        let prims: Vec<Prim> = figure
            .prims
            .iter()
            .map(|prim| self.pages.prim_row(prim))
            .collect();
        sync(&self.data.chart_prims, prims);
        let (x, y, w, h) = figure.plot;
        data.set_plot_x(x);
        data.set_plot_y(y);
        data.set_plot_width(w);
        data.set_plot_height(h);
        let (x, y, w, h) = figure.legend;
        data.set_legend_x(x);
        data.set_legend_y(y);
        data.set_legend_width(w);
        data.set_legend_height(h);
        let series = &self.data.chart.series;
        let empty = if series.is_empty() {
            tr("Choose a value under Data Sources and add it to the chart.")
        } else if series.iter().all(|line| line.hidden) {
            tr("All series are hidden. Show a series under Data Series.")
        } else if self
            .data
            .read
            .iter()
            .zip(series)
            .filter(|(_, line)| !line.hidden)
            .all(|(read, _)| {
                read.as_ref()
                    .is_some_and(|read| read.values.iter().all(Option::is_none))
            })
        {
            tr("Nothing was logged in this stretch.")
        } else {
            String::new()
        };
        data.set_chart_empty(empty.into());
        let marks = self
            .data
            .chart
            .marks
            .iter()
            .zip(&figure.notes)
            .map(|(mark, note)| {
                let (kind, text) = match mark {
                    Mark::Across { .. } => (0, ""),
                    Mark::Down { .. } => (1, ""),
                    Mark::Note { text, .. } => (2, text.as_str()),
                };
                let (x, y) = note.unwrap_or((-1000.0, -1000.0));
                ChartMark {
                    kind,
                    x,
                    y,
                    text: text.into(),
                }
            })
            .collect();
        sync(&self.data.marks_model, marks);
        self.data.figure = figure;
        self.refresh_legend();

        let lines = series
            .iter()
            .enumerate()
            .map(|(index, series)| {
                let log = self
                    .log_named(&series.log)
                    .map_or(series.log.as_str(), |state| state.log.name.as_str());
                LogLine {
                    statistics: self.range_statistics(index, series).into(),
                    shown: !series.hidden,
                    name: self
                        .series_label(series, self.info(&series.value))
                        .text()
                        .into(),
                    // i18n: where a series of a chart comes from and what it reads: {0} is a log, {1} a value, {2} a stretch of time
                    detail: trf(
                        "{0} · {1} · {2}",
                        &[
                            &log,
                            &self.title_of(&series.value),
                            &query_text(series.query),
                        ],
                    )
                    .into(),
                    colour: color(self.line_colour(index, series, dark)),
                    ..LogLine::default()
                }
            })
            .collect();
        sync(&self.data.lines, lines);
        let selected = usize::try_from(data.get_selected_line())
            .ok()
            .filter(|index| *index < series.len());
        if selected.is_none() {
            data.set_selected_line(if series.is_empty() { -1 } else { 0 });
        }
        let mut settings = Vec::new();
        if let Some(series) = selected
            .or((!series.is_empty()).then_some(0))
            .and_then(|index| series.get(index).map(|series| (index, series)))
            .map(|(index, series)| (self.line_colour(index, series, dark), series))
            .map(|(colour, series)| (colour, series.clone()))
        {
            let (colour, series) = series;
            settings.push(text_row("name", &tr("Name"), &self.series_name(&series)));
            let tenths = |thickness: f32| (thickness * 10.0).round() as i32;
            settings.push(PropRow {
                scale: 10,
                ..slider_row(
                    "thickness",
                    &tr("Line thickness"),
                    tenths(series.thickness),
                    (tenths(logchart::THICKNESS.0), tenths(logchart::THICKNESS.1)),
                )
            });
            settings.push(colour_row("colour", &tr("Colour"), colour));
            settings.push(switch_row("fill", &tr("Fill chart"), series.fill));
            if series.fill {
                settings.push(colour_row(
                    "fill-colour",
                    &tr("Fill colour"),
                    series.fill_colour.unwrap_or(colour.faded(0.22)),
                ));
            }
            settings.push(picker_row(
                "gaps",
                // i18n: what a line of a chart does where its value was not logged
                &tr("Data gaps"),
                &[
                    // i18n: a choice for "Data gaps"
                    tr("Draw the line across gaps").as_str(),
                    tr("Break the line at gaps").as_str(),
                ],
                usize::from(series.gaps == Gaps::Hide),
            ));
            settings.push(button_row("reload", &tr("Reload Chart Data")));
        }
        sync_props(&self.data.line_settings, settings);
        self.refresh_setup();
    }

    fn range_statistics(&self, index: usize, line: &Series) -> String {
        let range = query_text(line.query);
        let Some([min, max, mean]) = self
            .data
            .read
            .get(index)
            .and_then(|read| read.as_ref()?.statistics)
        else {
            return trf("{0} · No statistics available", &[&range]);
        };
        let info = self.info(&line.value);
        let format = |value| {
            logchart::with_unit(
                value,
                info.map_or(2, |i| i.decimals),
                info.map_or("", |i| i.unit),
            )
        };
        // i18n: {0} is the series' time range, followed by statistics of the original readings
        trf(
            "{0} · Minimum {1} · Maximum {2} · Average {3}",
            &[&range, &format(min), &format(max), &format(mean)],
        )
    }

    fn value_axes(&self) -> Vec<(String, String)> {
        let mut axes: Vec<(String, String)> = Vec::new();
        for series in &self.data.chart.series {
            let unit = self.info(&series.value).map_or("", |info| info.unit);
            let kind = logchart::unit_kind(unit);
            if !axes.iter().any(|(known, _)| *known == kind) {
                axes.push((kind, unit.to_string()));
            }
        }
        axes
    }

    fn refresh_setup(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let data = window.global::<Data>();
        let axes = self.value_axes();
        let mut tabs = vec![
            SharedString::from(tr("Chart")),
            SharedString::from(tr("Time Axis")),
        ];
        for (place, (_, unit)) in axes.iter().enumerate() {
            tabs.push(if unit.is_empty() {
                // i18n: a tab of a chart's setup: {0} is the number of the value axis
                trf("Value Axis {0}", &[&(place + 1)]).into()
            } else {
                // i18n: a tab of a chart's setup: {0} is the number of the value axis, {1} its unit
                trf("Value Axis {0} ({1})", &[&(place + 1), unit]).into()
            });
        }
        let count = tabs.len();
        sync(&self.data.setup_tabs, tabs);
        let tab = usize::try_from(data.get_setup_tab()).unwrap_or(0);
        let tab = if tab >= count {
            data.set_setup_tab(0);
            0
        } else {
            tab
        };
        let setup = &self.data.chart.setup;
        let mut rows = Vec::new();
        let axis_rows = |rows: &mut Vec<PropRow>, axis: &logchart::Axis, unit: Option<&str>| {
            let title = axis
                .title
                .clone()
                .unwrap_or_else(|| unit.unwrap_or("").to_string());
            rows.push(text_row("axis-title", &tr("Axis title"), &title));
            rows.push(switch_row("values", &tr("Show values"), axis.values));
            rows.push(switch_row(
                "major",
                &tr("Show major grid lines"),
                axis.major_grid,
            ));
            rows.push(switch_row(
                "minor",
                &tr("Show minor grid lines"),
                axis.minor_grid,
            ));
            if unit.is_some() {
                rows.push(switch_row("auto", &tr("Automatic range"), axis.auto));
                if !axis.auto {
                    rows.push(number_row(
                        "low",
                        &tr("Minimum"),
                        axis.low,
                        100,
                        2,
                        (-1e7, 1e7),
                    ));
                    rows.push(number_row(
                        "high",
                        &tr("Maximum"),
                        axis.high,
                        100,
                        2,
                        (-1e7, 1e7),
                    ));
                }
            }
        };
        match tab {
            0 => {
                rows.push(text_row("title", &tr("Chart title"), &setup.title));
                rows.push(switch_row("stacked", &tr("Stack by unit"), setup.stacked));
                rows.push(switch_row("legend", &tr("Show legend"), setup.legend));
                let places: Vec<&str> = (0..logchart::LEGEND_PLACES.len())
                    .map(logchart::legend_place_name)
                    .collect();
                rows.push(picker_row(
                    "legend-at",
                    // i18n: where the legend of a chart stands
                    &tr("Legend"),
                    &places,
                    setup.legend_at.place(),
                ));
                rows.push(refusing(number_row(
                    "legend-width",
                    // i18n: width of the chart legend in logical pixels
                    &tr("Legend width (0 for auto)"),
                    f64::from(setup.legend_width),
                    1,
                    0,
                    (0.0, 600.0),
                )));
                rows.extend(self.data.csv.file_rows());
            }
            1 => axis_rows(&mut rows, &setup.time_axis, None),
            tab => {
                let (kind, unit) = &axes[tab - 2];
                axis_rows(&mut rows, &setup.value_axis(kind), Some(unit));
            }
        }
        sync_props(&self.data.setup_settings, rows);
    }

    pub(super) fn set_setup_setting(&mut self, key: &str, text: &str) {
        match key {
            "csv-time" => return self.set_csv_time(text),
            "file-layout" => return self.set_file_layout(text),
            _ => {}
        }
        let tab = self
            .window
            .upgrade()
            .and_then(|window| usize::try_from(window.global::<Data>().get_setup_tab()).ok())
            .unwrap_or(0);
        let axes = self.value_axes();
        let setup = &mut self.data.chart.setup;
        let number = text
            .trim()
            .parse::<f64>()
            .ok()
            .map(|hundredths| hundredths / 100.0);
        let axis = match tab {
            0 => {
                match key {
                    "title" => setup.title = text.trim().chars().take(120).collect(),
                    "stacked" => setup.stacked = text == "1",
                    "legend-width" => {
                        if let Ok(width) = text.parse::<u16>() {
                            setup.legend_width = width.min(600);
                        }
                    }
                    "legend" => setup.legend = text == "1",
                    "legend-at" => {
                        if let Some(at) = text
                            .parse::<usize>()
                            .ok()
                            .and_then(logchart::LegendAt::at_place)
                        {
                            setup.legend_at = at;
                        }
                    }
                    _ => {}
                }
                self.refresh_lines();
                return;
            }
            1 => &mut setup.time_axis,
            tab => match axes.get(tab - 2) {
                Some((kind, _)) => setup.value_axis_mut(kind),
                None => return,
            },
        };
        match key {
            "axis-title" => axis.title = Some(text.trim().chars().take(80).collect()),
            "values" => axis.values = text == "1",
            "major" => axis.major_grid = text == "1",
            "minor" => axis.minor_grid = text == "1",
            "auto" => {
                axis.auto = text == "1";
                if !axis.auto
                    && let Some((kind, _)) = axes.get(tab.wrapping_sub(2))
                    && let Some(drawn) =
                        self.data.figure.axes.iter().find(|axis| axis.unit == *kind)
                {
                    (axis.low, axis.high) = (drawn.low, drawn.high);
                }
            }
            "low" => axis.low = number.unwrap_or(axis.low),
            "high" => axis.high = number.unwrap_or(axis.high),
            _ => {}
        }
        if axis.high <= axis.low {
            axis.high = axis.low + 1.0;
        }
        if matches!(key, "auto" | "low" | "high")
            && let Some((kind, _)) = axes.get(tab.wrapping_sub(2))
        {
            self.data.view.values.retain(|(known, _)| known != kind);
        }
        self.refresh_lines();
    }

    pub(super) fn line_selected(&mut self) {
        self.refresh_lines();
    }

    fn selected_line(&self) -> Option<usize> {
        let window = self.window.upgrade()?;
        usize::try_from(window.global::<Data>().get_selected_line())
            .ok()
            .filter(|index| *index < self.data.chart.series.len())
    }

    pub(super) fn set_line_setting(&mut self, key: &str, text: &str) {
        let Some(index) = self.selected_line() else {
            return;
        };
        let dark = self.dark();
        let colour = self.line_colour(index, &self.data.chart.series[index], dark);
        let series = &mut self.data.chart.series[index];
        match key {
            "name" => {
                let name: String = text.trim().chars().take(60).collect();
                if super::aquaero::slot(&series.value).is_some() {
                    series.follow_source = Some(name.is_empty());
                    series.name = name;
                } else if !name.is_empty() {
                    series.name = name;
                }
            }
            "thickness" => {
                if let Ok(tenths) = text.parse::<f32>() {
                    let thickness = tenths / 10.0;
                    if (logchart::THICKNESS.0..=logchart::THICKNESS.1).contains(&thickness) {
                        series.thickness = thickness;
                    }
                }
            }
            "colour" => series.colour = Colour::parse(text).or(Some(colour)),
            "fill" => series.fill = text == "1",
            "fill-colour" => series.fill_colour = Colour::parse(text).or(series.fill_colour),
            "gaps" => {
                series.gaps = if text == "1" { Gaps::Hide } else { Gaps::Fill };
            }
            "reload" => {
                self.query_lines([index]);
                return;
            }
            _ => {}
        }
        self.refresh_lines();
    }

    pub(super) fn toggle_line(&mut self, index: i32) {
        if let Some(line) = self.data.chart.series.get_mut(index as usize) {
            line.hidden = !line.hidden;
            self.refresh_lines();
        }
    }

    pub(super) fn remove_line(&mut self, index: i32) {
        let Some(index) = usize::try_from(index)
            .ok()
            .filter(|index| *index < self.data.chart.series.len())
        else {
            return;
        };
        self.data.chart.series.remove(index);
        self.data.read.remove(index);
        self.data.asked = std::mem::take(&mut self.data.asked)
            .into_iter()
            .filter(|(line, _)| *line != index)
            .map(|(line, asked)| (if line > index { line - 1 } else { line }, asked))
            .collect();
        self.refresh_lines();
    }

    pub(super) fn zoom_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let figure = &self.data.figure;
        let (left, right) = (f64::from(x0.min(x1)), f64::from(x0.max(x1)));
        let (top, bottom) = (f64::from(y0.min(y1)), f64::from(y0.max(y1)));
        let time = (figure.time_at(left), figure.time_at(right));
        if time.1 - time.0 < 1.0 {
            return;
        }
        let values = figure
            .axes
            .iter()
            .enumerate()
            .filter_map(|(place, axis)| {
                if self.data.chart.setup.stacked && figure.axes.len() > 1 {
                    return Some((axis.unit.clone(), (axis.low, axis.high)));
                }
                let low = figure.value_at(place, bottom)?;
                let high = figure.value_at(place, top)?;
                (high > low).then(|| (axis.unit.clone(), (low, high)))
            })
            .collect();
        self.data.view = View {
            time: Some(time),
            values,
        };
        self.refresh_lines();
    }

    pub(super) fn zoom_reset(&mut self) {
        self.data.view = View::default();
        self.refresh_lines();
    }

    pub(super) fn zoom(&mut self, factor: f32, at: f32) {
        let (from, to) = self.data.figure.time;
        let at = f64::from(at.clamp(0.0, 1.0));
        let held = from + at * (to - from);
        let span = ((to - from) * f64::from(factor)).clamp(SHORTEST as f64, LONGEST as f64);
        self.data.view.time = Some((held - at * span, held + (1.0 - at) * span));
        self.refresh_lines();
    }

    pub(super) fn pan(&mut self, dx: f32, dy: f32) {
        let figure = &self.data.figure;
        let (from, to) = figure.time;
        let by = -f64::from(dx) * (to - from);
        let values = figure
            .axes
            .iter()
            .map(|axis| {
                let by = f64::from(dy) * (axis.high - axis.low);
                (axis.unit.clone(), (axis.low + by, axis.high + by))
            })
            .collect();
        self.data.view = View {
            time: Some((from + by, to + by)),
            values,
        };
        self.refresh_lines();
    }

    fn refresh_legend(&self) {
        let width = self.data.figure.legend.2;
        let dark = self.dark();
        let pointer = self.pointer_time();
        let rows = self
            .data
            .chart
            .series
            .iter()
            .enumerate()
            .filter(|(_, line)| !line.hidden)
            .map(|(i, line)| {
                let info = self.info(&line.value);
                let label = self.series_label(line, info);
                let unit = info.map_or("", |info| info.unit);
                let point = self.data.read[i]
                    .as_ref()
                    .and_then(|read| logchart::point_at(read, pointer));
                let dot = point.filter(|_| pointer.is_some()).and_then(|point| {
                    let kind = logchart::unit_kind(unit);
                    self.data.figure.place_of(&kind, point)
                });
                let (dot_x, dot_y) = dot.unwrap_or((-100.0, -100.0));
                let (name, detail) = label.legend(
                    point.map(|(_, value)| value as f32),
                    info.map_or(2, |i| i.decimals),
                    unit,
                    width,
                );
                LogLine {
                    dot_x,
                    dot_y,
                    name: name.into(),
                    detail: detail.into(),
                    colour: color(self.line_colour(i, line, dark)),
                    ..LogLine::default()
                }
            })
            .collect();
        sync(&self.data.legend, rows);
    }

    fn pointer_time(&self) -> Option<f64> {
        self.data
            .pointer
            .map(|along| self.data.figure.time_at(along))
    }

    pub(super) fn pointer_at(&mut self, along: f32) {
        let pointer = (along >= 0.0).then(|| f64::from(along));
        if pointer != self.data.pointer {
            self.data.pointer = pointer;
            self.refresh_legend();
        }
    }

    pub(super) fn chart_clicked(&mut self, x: f32, y: f32) {
        let tool = self
            .window
            .upgrade()
            .map_or(0, |window| window.global::<Data>().get_tool());
        let figure = &self.data.figure;
        let time = figure.time_at(f64::from(x));
        let axis = figure
            .axes
            .iter()
            .rposition(|axis| axis.top > 0.0 && axis.top <= y * figure.plot.3)
            .unwrap_or(0);
        let unit = figure.axes.get(axis).map(|axis| axis.unit.clone());
        let value = figure.value_at(axis, f64::from(y));
        match tool {
            2 => self.data.chart.marks.push(Mark::Across {
                level: y,
                value,
                unit,
            }),
            3 => self.data.chart.marks.push(Mark::Down { time }),
            4 => self.data.chart.marks.push(Mark::Note {
                time,
                unit,
                level: y,
                value,
                // i18n: what a new note on a chart says until it is written over
                text: tr("Note"),
            }),
            5 => {
                let (left, top, width, height) = figure.plot;
                let nearest = self
                    .data
                    .chart
                    .marks
                    .iter()
                    .zip(&figure.notes)
                    .enumerate()
                    .filter_map(|(index, (mark, position))| {
                        let (mx, my) = (*position)?;
                        let dx = mx - left - x * width;
                        let dy = my - top - y * height;
                        let distance = match mark {
                            Mark::Across { .. } => dy.abs(),
                            Mark::Down { .. } => dx.abs(),
                            Mark::Note { .. } => dx.hypot(dy),
                        };
                        Some((index, distance))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((index, distance)) = nearest
                    && distance < 8.0
                {
                    self.data.chart.marks.remove(index);
                }
            }
            _ => {}
        }
        self.refresh_lines();
    }

    pub(super) fn set_mark_text(&mut self, index: i32, text: &str) {
        if let Some(Mark::Note { text: note, .. }) = usize::try_from(index)
            .ok()
            .and_then(|index| self.data.chart.marks.get_mut(index))
        {
            *note = text.chars().take(120).collect();
            self.refresh_lines();
        }
    }

    pub(super) fn refresh_chart_name(&mut self) {
        if !self.data.named
            && let Some(window) = self.window.upgrade()
        {
            window
                .global::<Data>()
                .set_chart_name(tr("New chart").into());
        }
    }

    pub(super) fn close_chart(&mut self) {
        self.data.chart.series.clear();
        self.data.chart.marks.clear();
        self.data.read.clear();
        self.data.asked.clear();
        self.data.view = View::default();
        self.data.named = false;
        self.refresh_chart_name();
        self.refresh_lines();
    }

    fn charts_changed(&mut self) {
        if let Err(error) = self.data.save_charts() {
            // i18n: {0} is what the system said went wrong
            self.problem(&trf("Cannot save the charts: {0}", &[&error]));
        }
        let names: Vec<SharedString> = self
            .data
            .chart_names()
            .into_iter()
            .map(SharedString::from)
            .collect();
        self.data.chart_names.set_vec(names);
        self.refresh_elements();
    }

    pub(super) fn save_chart(&mut self, name: &str) {
        let name: String = name.trim().chars().take(60).collect();
        if name.is_empty() {
            self.problem(&tr("Give the chart a name to save it under."));
            return;
        }
        let chart = SavedChart::new(name.clone(), &self.data.chart);
        match self.data.charts.iter_mut().find(|known| known.name == name) {
            Some(known) => *known = chart,
            None => self.data.charts.push(chart),
        }
        self.data.page_data.remove(&name);
        self.data.named = true;
        if let Some(window) = self.window.upgrade() {
            window.global::<Data>().set_chart_name(name.into());
        }
        self.charts_changed();
    }

    pub(super) fn load_chart(&mut self, index: i32) {
        let Some(saved) = self
            .data
            .chart_at(index)
            .map(|place| self.data.charts[place].clone())
        else {
            return;
        };
        let series = saved.series_with(&self.data.logs, |value| self.known_title(value));
        let log_gone = saved.series.is_empty()
            && saved
                .log
                .as_ref()
                .is_some_and(|log| !self.data.logs.iter().any(|state| &state.log.id == log));
        if log_gone {
            self.problem(&tr("The log this chart was made from is no longer there."));
            return;
        }
        self.data.read = vec![None; series.len()];
        self.data.asked.clear();
        self.data.chart = Chart {
            series,
            setup: saved.setup,
            marks: saved.marks,
        };
        self.data.view = View::default();
        self.data.named = true;
        if let Some(window) = self.window.upgrade() {
            let data = window.global::<Data>();
            data.set_chart_name(saved.name.as_str().into());
            data.set_selected_line(0);
        }
        self.query_log();
        self.refresh_lines();
    }

    pub(super) fn delete_chart(&mut self, index: i32) {
        if let Some(place) = self.data.chart_at(index) {
            let gone = self.data.charts.remove(place);
            self.data.page_data.remove(&gone.name);
            self.charts_changed();
        }
    }

    pub(super) fn log_chart_prims(
        &self,
        chart: &str,
        w: f32,
        h: f32,
        background: bool,
    ) -> Vec<drawing::Prim> {
        let ink = Ink {
            ground: background.then_some(crate::pages::model::CARD),
            text: Colour::rgb(0xE9_EFF5),
            dim: Colour::rgb(0xA0_A0A0),
            grid: Colour::rgb(0x2A_3644),
            minor_grid: Colour::rgb(0x1F_2934),
            axis: Colour::rgb(0x5C_6D7E),
            legend: Colour(0xE61F_2D3B),
            legend_edge: Colour::rgb(0x3A_4B5D),
            mark: Colour::rgb(0xE0_A020),
            on_mark: Colour::rgb(0x0B_1016),
        };
        let Some(saved) = self.data.charts.iter().find(|saved| saved.name == chart) else {
            let text = if chart.is_empty() {
                tr("Choose a saved chart in the settings")
            } else {
                tr("This chart is no longer saved")
            };
            let mut prims = Vec::new();
            if let Some(ground) = ink.ground {
                prims.push(drawing::Prim {
                    x: 0.0,
                    y: 0.0,
                    w,
                    h,
                    shape: Shape::Rectangle,
                    fill: Some(Brush::Solid(ground)),
                    stroke: None,
                    stroke_width: 0.0,
                    radius: 0.0,
                    motion: Motion::Still,
                });
            }
            prims.push(drawing::Prim {
                x: 8.0,
                y: 2.0,
                w: (w - 16.0).max(0.0),
                h: 22.0,
                shape: Shape::Text {
                    text,
                    size: 13.0,
                    bold: false,
                    wrap: false,
                    across: Align::Start,
                    down: Align::Centre,
                    turns: 0,
                    face: drawing::Face::default(),
                },
                fill: Some(Brush::Solid(Colour::rgb(0xA0_A0A0))),
                stroke: None,
                stroke_width: 0.0,
                radius: 0.0,
                motion: Motion::Still,
            });
            return prims;
        };
        let chart = Chart {
            series: saved.series_with(&self.data.logs, |value| self.known_title(value)),
            setup: saved.setup.clone(),
            marks: saved.marks.clone(),
        };
        let read = self
            .data
            .page_data
            .get(&saved.name)
            .map_or_else(Vec::new, |(_, read)| read.clone());
        self.chart_figure(
            &chart,
            &read,
            &View::default(),
            (w, h, ink, None, true),
            true,
        )
        .prims
    }

    pub(super) fn refresh_page_charts(&mut self, charts: &[(String, u32)]) {
        for (name, _) in charts {
            let Some(saved) = self.data.charts.iter().find(|saved| &saved.name == name) else {
                continue;
            };
            let every = refresh_every(charts, name);
            let fresh = self
                .data
                .page_data
                .get(name)
                .is_some_and(|(asked, _)| now() < asked + every);
            let asked_already = self
                .data
                .page_queries
                .values()
                .any(|(asked, _)| asked == name);
            if fresh || asked_already || self.backend.is_none() {
                continue;
            }
            let series = saved.series_with(&self.data.logs, |value| self.known_title(value));
            let end = now();
            let mut requests = Vec::new();
            for ((log, from, to), lines) in self.same_stretch(&series, 0..series.len(), end) {
                let query = self.data.next_page_query;
                self.data.next_page_query =
                    PAGE_QUERIES + (query - PAGE_QUERIES + 1) % PAGE_QUERIES;
                let values = lines
                    .iter()
                    .map(|&line| series[line].value.clone())
                    .collect();
                self.data.page_queries.insert(query, (name.clone(), lines));
                requests.push((
                    query,
                    Request::QueryLog {
                        query,
                        log,
                        values,
                        from,
                        to,
                        points: 400,
                        replaces: None,
                    },
                ));
            }
            if requests.is_empty() {
                continue;
            }
            let kept = self
                .data
                .page_data
                .remove(name)
                .map(|(_, read)| read)
                .unwrap_or_default();
            let mut read = vec![None; series.len()];
            for (slot, old) in read.iter_mut().zip(kept) {
                *slot = old;
            }
            self.data.page_data.insert(name.clone(), (end, read));
            for (query, request) in requests {
                self.send(request, Awaiting::Query(query));
            }
        }
    }

    pub fn chart_is_empty(&self) -> bool {
        self.data.chart.series.is_empty()
    }

    pub fn log_csv(&self) -> String {
        let series = &self.data.chart.series;
        let mut rows: BTreeMap<u64, Vec<Option<f32>>> = BTreeMap::new();
        for (index, read) in self.data.read.iter().enumerate() {
            let Some(read) = read else { continue };
            for (step, value) in read.values.iter().enumerate() {
                if let Some(value) = value {
                    let time = read.start + read.step * step as u64;
                    rows.entry(time).or_insert_with(|| vec![None; series.len()])[index] =
                        Some(*value);
                }
            }
        }
        let mut text = logfile::csv_heading(series.iter().map(|series| {
            let unit = self.info(&series.value).map_or("", |info| info.unit);
            logfile::csv_column(&self.series_name(series), unit)
        }));
        for (time, values) in rows {
            text.push_str(&coldplate_engine::datalog::csv_time(
                time,
                self.data.csv.time,
            ));
            for value in values {
                text.push(',');
                if let Some(value) = value {
                    let _ = write!(text, "{value}");
                }
            }
            text.push('\n');
        }
        text
    }

    pub fn log_xml(&self) -> String {
        let series = &self.data.chart.series;
        let (from, to) = self.data.figure.time;
        let mut text = logfile::xml_begin(from as u64, to as u64);
        for (series, read) in series.iter().zip(&self.data.read) {
            let info = self.info(&series.value);
            text.push_str(&logfile::xml_series(
                &series.log,
                &series.value,
                &self.series_name(series),
                info.map_or("", |info| info.unit),
            ));
            if let Some(read) = read {
                for (step, value) in read.values.iter().enumerate() {
                    if let Some(value) = value {
                        text.push_str(&logfile::xml_value(
                            read.start + read.step * step as u64,
                            value,
                        ));
                    }
                }
            }
            text.push_str(logfile::XML_SERIES_END);
        }
        text.push_str(logfile::XML_END);
        text
    }

    pub(super) fn exports_arrived(
        &mut self,
        exports: Vec<ExportSet>,
        problems: BTreeMap<String, String>,
    ) {
        self.data.export_problems = problems;
        self.data.exports_confirmed.clone_from(&exports);
        self.show_exports(exports);
    }

    pub(super) fn exports_refused(&mut self) {
        self.show_exports(self.data.exports_confirmed.clone());
    }

    fn show_exports(&mut self, exports: Vec<ExportSet>) {
        self.data.exports = exports;
        self.refresh_exports();
    }

    pub(super) fn refresh_exports(&mut self) {
        self.refresh_tiles();
        let cards = self
            .data
            .exports
            .iter()
            .enumerate()
            .map(|(index, export)| {
                let path = Path::new(&export.path);
                let interval = u64::from(export.interval);
                ExportCard {
                    name: export.name.as_str().into(),
                    r#type: export_type(export),
                    about: about_export(export).into(),
                    layout: csv::layout_place(export.layout) as i32,
                    file: file_name(path).into(),
                    folder: if export.memory {
                        MEMORY_FOLDER.into()
                    } else {
                        path.parent()
                            .map_or_else(String::new, |folder| folder.display().to_string())
                            .into()
                    },
                    memory: export.memory,
                    warning: self.export_warning(export).into(),
                    active: export.active,
                    interval: duration_text(interval).into(),
                    interval_choice: preset_at(&INTERVALS, interval),
                    tiles: self.data.export_tiles.of(index),
                }
            })
            .collect();
        sync(&self.data.export_cards, cards);
        self.refresh_source_panel();
    }

    fn export_warning(&self, export: &ExportSet) -> String {
        let sharing = self
            .data
            .exports
            .iter()
            .find(|other| other.id != export.id && other.shares_file(export));
        if let Some(other) = sharing {
            // i18n: {0} is the name of another automatic export
            trf(
                "Export “{0}” uses the same file. Only the last of them in the list writes to it. Choose another file for one of them.",
                &[&other.name],
            )
        } else if let Some(problem) = self.data.export_problems.get(&export.id) {
            // i18n: {0} is what the system said went wrong
            trf(
                "The file cannot be written: {0}. A folder that is not there is not made; the export is tried again at its next time.",
                &[problem],
            )
        } else {
            String::new()
        }
    }

    fn send_exports(&mut self) {
        let exports = self.data.exports.clone();
        let protocol = coldplate_ipc::PROTOCOL;
        self.send(Request::SetExports { exports, protocol }, Awaiting::Exports);
        self.refresh_exports();
    }

    pub(super) fn add_export(&mut self) {
        let taken: Vec<&str> = self
            .data
            .exports
            .iter()
            .map(|export| export.id.as_str())
            .collect();
        let id = free_id(ExportSet::UNTYPED, &taken);
        // i18n: the name a new export gets; {0} is a number
        let name = trf("Export {0}", &[&(self.data.exports.len() + 1)]);
        let path = self
            .own_export_folder()
            .map_or_else(PathBuf::new, |folder| {
                folder.join(own_export_name("", &self.data.exports))
            });
        self.data.exports.push(ExportSet {
            id,
            name,
            path: path.to_string_lossy().into_owned(),
            active: false,
            layout: Layout::Windows,
            ..ExportSet::default()
        });
        if let Some(window) = self.data_global() {
            let data = window.global::<Data>();
            data.set_exports_added(data.get_exports_added().wrapping_add(1));
        }
        self.send_exports();
    }

    pub(super) fn delete_export(&mut self, index: i32) {
        if let Some(index) = place(&self.data.exports, index) {
            self.data.exports.remove(index);
            self.send_exports();
        }
    }

    fn own_export_folder(&self) -> Option<PathBuf> {
        let folder = self.exports_folder.clone()?;
        fs::create_dir_all(&folder).ok()?;
        Some(folder)
    }

    pub fn set_export_setting(&mut self, index: i32, key: &str, text: &str) {
        let Some(index) = place(&self.data.exports, index) else {
            return;
        };
        let interval = (key == "interval")
            .then(|| self.time_set(text, &INTERVALS, (1, 3600)))
            .flatten();
        let own_folder = matches!(key, "type" | "file")
            .then(|| self.own_export_folder())
            .flatten();
        let mut others = self.data.exports.clone();
        let mut export = others.remove(index);
        match key {
            "name" => {
                let name: String = text.trim().chars().take(60).collect();
                if name.is_empty() {
                    return;
                }
                export.name = name;
            }
            // An older version would write a JSON file for an active export without a type.
            "active" if text == "1" && !export.typed() => {
                self.problem(&tr("Choose the export type first."));
                self.refresh_exports();
                return;
            }
            "active" => export.active = text == "1",
            "layout" => {
                let Some(layout) = csv::layout_at(text) else {
                    return;
                };
                export.layout = layout;
            }
            "type" => {
                let Some(&(_, memory, format)) = text
                    .parse::<usize>()
                    .ok()
                    .and_then(|place| EXPORT_TYPES.get(place))
                else {
                    return;
                };
                if export.typed() && (export.memory, export.format) == (memory, format) {
                    return;
                }
                if !export.typed() {
                    let taken: Vec<&str> = others.iter().map(|other| other.id.as_str()).collect();
                    export.id = free_id("export", &taken);
                }
                // A CSV file keeps its name in shared memory, so its rows can still be there.
                let rows_kept = export.memory || export.format == ExportFormat::Csv;
                (export.memory, export.format) = (memory, format);
                let before = file_name(Path::new(&export.path));
                let mut name = with_ending(&before, format, memory);
                if rows_kept
                    && !memory
                    && !name.is_empty()
                    && !name.ends_with(export_ending(format))
                {
                    name.push_str(export_ending(format));
                }
                let folder = export_folder(&export).or(own_folder.clone());
                let taken = |name: &str| {
                    let path = folder.as_deref().map(|folder| folder.join(name));
                    others.iter().any(|other| {
                        !other.memory && path.as_deref() == Some(Path::new(&other.path))
                    })
                };
                if name.is_empty() || (folder == own_folder && taken(&name)) {
                    name = own_export_name(export_ending(format), &others);
                }
                export.path = joined(folder.as_deref(), &name);
            }
            "file" => {
                let name = text.trim();
                if name.contains('/') {
                    self.problem(&tr(
                        "Give only the name of the file here. Its folder goes into the field below.",
                    ));
                    self.refresh_exports();
                    return;
                }
                if name.is_empty() {
                    return;
                }
                let name = if export.memory || !export.typed() || name.contains('.') {
                    name.to_string()
                } else {
                    format!("{name}{}", export_ending(export.format))
                };
                let folder = export_folder(&export).or(own_folder);
                export.path = joined(folder.as_deref(), &name);
            }
            "folder" => {
                let home = std::env::var_os("HOME").map(PathBuf::from);
                let Some(folder) = full_path(text, home.as_deref()) else {
                    self.problem(&tr("Give a full path, such as ~/Documents/Coldplate"));
                    self.refresh_exports();
                    return;
                };
                let name = match file_name(Path::new(&export.path)) {
                    name if name.is_empty() => {
                        own_export_name(export_ending(export.format), &others)
                    }
                    name => name,
                };
                export.path = joined(Some(&folder), &name);
            }
            "interval" => {
                let Some(seconds) = interval else {
                    return;
                };
                export.interval = seconds as u32;
            }
            _ => return,
        }
        self.data.exports[index] = export;
        self.send_exports();
    }

    pub fn export_folder(&self, index: i32) -> Option<PathBuf> {
        card(&self.data.exports, index).and_then(export_folder)
    }

    pub(super) fn add_exported(&mut self, index: i32, id: &str) {
        let Some(index) = place(&self.data.exports, index) else {
            return;
        };
        if add_value(&mut self.data.exports[index].values, id) {
            self.send_exports();
        }
    }

    pub(super) fn remove_exported(&mut self, index: i32, id: &str) {
        let Some(index) = place(&self.data.exports, index) else {
            return;
        };
        self.data.exports[index].values.retain(|value| value != id);
        self.send_exports();
    }
}

fn card_texts(data: &Data) {
    data.set_interval_times(time_row("", "", 0, &INTERVALS));
    data.set_keep_times(time_row("", "", 0, &KEEP));
    let types: Vec<SharedString> = EXPORT_TYPES
        .iter()
        .map(|(name, ..)| tr_static(name).into())
        .collect();
    let chips = |text: fn(usize) -> String| {
        let texts = (0..logchart::LATEST.len()).map(|place| text(place).into());
        ModelRc::from(texts.collect::<Vec<SharedString>>().as_slice())
    };
    data.set_latest_choices(chips(latest_chip));
    data.set_latest_names(chips(|place| {
        tr_static(logchart::LATEST[place].1).to_string()
    }));
    data.set_export_types(ModelRc::from(types.as_slice()));
    let layouts = csv::layouts().map(|(_, name)| SharedString::from(name));
    data.set_file_layouts(ModelRc::from(layouts.as_slice()));
}

fn place<T>(cards: &[T], index: i32) -> Option<usize> {
    usize::try_from(index)
        .ok()
        .filter(|index| *index < cards.len())
}

fn card<T>(cards: &[T], index: i32) -> Option<&T> {
    cards.get(usize::try_from(index).ok()?)
}

fn add_value(values: &mut Vec<String>, id: &str) -> bool {
    let new = !values.iter().any(|value| value == id);
    if new {
        values.push(id.to_string());
    }
    new
}

fn preset_at(presets: &[(u64, &str)], seconds: u64) -> i32 {
    presets
        .iter()
        .position(|(preset, _)| *preset == seconds)
        .map_or(-1, |place| place as i32)
}

fn log_note(state: &LogState) -> String {
    match state.since {
        // i18n: {0} is a date with the time of day; shown while the log is switched off
        Some(since) if !state.log.active => trf(
            "This log begins {0}. Logging is off.",
            &[&time_label(since, true)],
        ),
        // i18n: shown while a log that holds no readings is switched off
        None if !state.log.active => tr("Nothing has been logged yet. Logging is off."),
        // i18n: {0} is a date with the time of day
        Some(since) => trf(
            "This log begins {0}. The service writes it, also while this window is closed.",
            &[&time_label(since, true)],
        ),
        None => tr(
            "Nothing has been logged yet. The service writes the log, also while this window is closed.",
        ),
    }
}

fn export_type(export: &ExportSet) -> i32 {
    if !export.typed() {
        return -1;
    }
    EXPORT_TYPES
        .iter()
        .position(|(_, memory, format)| *memory == export.memory && *format == export.format)
        .map_or(3, |place| place as i32)
}

fn about_export(export: &ExportSet) -> String {
    if !export.typed() {
        return tr("Choose the export type first.");
    }
    if export.memory {
        let file = export
            .file()
            .unwrap_or_else(|| PathBuf::from(MEMORY_FOLDER));
        // i18n: {0} is the file with its folder
        let mut about = trf(
            "Kept in the computer's memory as {0}; other programs read it from there. It is replaced each time, so it always holds the newest values only.",
            &[&file.display()],
        );
        if !export.layout.is_own() {
            about.push('\n');
            about.push_str(tr_static(IN_WORLD_TIME));
        }
        return about;
    }
    let mut about = if export.format == ExportFormat::Csv {
        tr("A new row is added to the end of the file each time.")
    } else {
        tr("The file is replaced each time, so it always holds the newest values only.")
    };
    let mut add = |line: String| {
        about.push('\n');
        about.push_str(&line);
    };
    if !export.layout.is_own() {
        add(tr_static(IN_WORLD_TIME).to_string());
    }
    let sandboxed = crate::screenshot::sandboxed();
    if sandboxed {
        add(tr(
            "In the Flatpak, Coldplate writes only into its own folder and into a folder chosen with the button.",
        ));
    }
    let file = export.file().unwrap_or_default();
    let shown = crate::screenshot::shown(&file);
    if shown != file {
        add(if sandboxed {
            // i18n: {0} is the file with its folder
            trf("Other programs find the file at {0}.", &[&shown.display()])
        } else {
            // i18n: {0} is the file with its folder
            trf(
                "This folder was chosen in the Flatpak. The file is written to {0}.",
                &[&shown.display()],
            )
        });
    }
    about
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn export_folder(export: &ExportSet) -> Option<PathBuf> {
    Path::new(&export.path)
        .parent()
        .filter(|folder| folder.is_absolute())
        .map(Path::to_path_buf)
}

fn joined(folder: Option<&Path>, name: &str) -> String {
    folder
        .map_or_else(|| PathBuf::from(name), |folder| folder.join(name))
        .to_string_lossy()
        .into_owned()
}

fn export_ending(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Xml => ".xml",
        ExportFormat::Csv => ".csv",
        ExportFormat::Json => ".json",
    }
}

fn with_ending(name: &str, format: ExportFormat, memory: bool) -> String {
    let stem = [".xml", ".csv", ".json"]
        .iter()
        .find_map(|ending| name.strip_suffix(ending));
    match stem {
        Some(stem) => format!("{stem}{}", export_ending(format)),
        None if memory || name.is_empty() || name.contains('.') => name.to_string(),
        None => format!("{name}{}", export_ending(format)),
    }
}

fn own_export_name(ending: &str, others: &[ExportSet]) -> String {
    let taken: Vec<String> = others
        .iter()
        .filter_map(|other| {
            let stem = Path::new(&other.path).file_stem()?;
            Some(stem.to_string_lossy().into_owned())
        })
        .collect();
    let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
    format!("{}{ending}", free_id(EXPORT_NAME, &taken))
}

fn full_path(text: &str, home: Option<&Path>) -> Option<PathBuf> {
    let text = text.trim();
    let path = match text.strip_prefix("~/") {
        Some(rest) => home?.join(rest),
        None if text == "~" => home?.to_path_buf(),
        None => PathBuf::from(text),
    };
    path.is_absolute().then_some(path)
}
