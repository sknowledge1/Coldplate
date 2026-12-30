use std::fmt::Write as _;

use coldplate_ipc::LogSeries;
use coldplate_ipc::i18n::{tr_later, tr_static, trc, trf};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::pages::drawing::{Align, Brush, Face, Motion, Prim, Shape};
use crate::pages::palette::Colour;
use crate::pages::render::likely_width;
use crate::region::{clock_text, day_halves, short_clock_text};

pub const THICKNESS: (f32, f32) = (1.0, 8.0);
pub const NEW_THICKNESS: f32 = 2.0;
/// The thickness of a series that was saved without one.
pub const OLD_THICKNESS: f32 = 1.5;
const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
pub const LATEST: [(u64, &str); 7] = [
    // i18n: a choice of how far back a chart reads: the last hour
    (HOUR, tr_later("1 h")),
    // i18n: a choice of how far back a chart reads: the last 8 hours
    (8 * HOUR, tr_later("8 h")),
    // i18n: a choice of how far back a chart reads: the last day
    (DAY, tr_later("1 day")),
    // i18n: a choice of how far back a chart reads: the last week
    (7 * DAY, tr_later("1 week")),
    // i18n: a choice of how far back a chart reads: the last 30 days
    (30 * DAY, tr_later("1 month")),
    // i18n: a choice of how far back a chart reads: the last 365 days
    (365 * DAY, tr_later("1 year")),
    // i18n: a choice of how far back a chart reads: everything the log holds
    (0, tr_later("All")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Query {
    Latest { seconds: u64 },
    Between { from: u64, to: u64 },
}

impl Default for Query {
    fn default() -> Self {
        Self::Latest { seconds: HOUR }
    }
}

impl Query {
    pub fn stretch(self, now: u64, first: Option<u64>) -> (u64, u64) {
        match self {
            Self::Latest { seconds: 0 } => (first.unwrap_or(now).min(now), now),
            Self::Latest { seconds } => (now.saturating_sub(seconds), now),
            Self::Between { from, to } => (from.min(to), from.max(to)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gaps {
    #[default]
    Fill,
    Hide,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Series {
    pub log: String,
    pub value: String,
    pub name: String,
    pub hidden: bool,
    pub query: Query,
    #[serde(default = "old_thickness")]
    pub thickness: f32,
    pub colour: Option<Colour>,
    pub fill: bool,
    pub fill_colour: Option<Colour>,
    pub gaps: Gaps,
    // With automatic names, keep the saved title for when the source is offline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_source: Option<bool>,
}

fn old_thickness() -> f32 {
    OLD_THICKNESS
}

impl Default for Series {
    fn default() -> Self {
        Self {
            log: String::new(),
            value: String::new(),
            name: String::new(),
            hidden: false,
            query: Query::default(),
            thickness: NEW_THICKNESS,
            colour: None,
            fill: false,
            fill_colour: None,
            gaps: Gaps::Fill,
            follow_source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Axis {
    pub title: Option<String>,
    pub values: bool,
    pub major_grid: bool,
    pub minor_grid: bool,
    pub auto: bool,
    pub low: f64,
    pub high: f64,
}

impl Default for Axis {
    fn default() -> Self {
        Self {
            title: None,
            values: true,
            major_grid: true,
            minor_grid: false,
            auto: true,
            low: 0.0,
            high: 100.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ValueAxis {
    pub unit: String,
    #[serde(flatten)]
    pub axis: Axis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegendAt {
    pub row: u8,
    pub column: u8,
    pub outside: bool,
}

impl Default for LegendAt {
    fn default() -> Self {
        Self {
            row: 0,
            column: 2,
            outside: false,
        }
    }
}

pub const LEGEND_PLACES: [(u8, u8, bool, &str); 16] = [
    // i18n: a place of a chart's legend
    (0, 0, false, tr_later("Top left, inside")),
    // i18n: a place of a chart's legend
    (0, 1, false, tr_later("Top center, inside")),
    // i18n: a place of a chart's legend
    (0, 2, false, tr_later("Top right, inside")),
    // i18n: a place of a chart's legend
    (1, 0, false, tr_later("Middle left, inside")),
    // i18n: a place of a chart's legend
    (1, 2, false, tr_later("Middle right, inside")),
    // i18n: a place of a chart's legend
    (2, 0, false, tr_later("Bottom left, inside")),
    // i18n: a place of a chart's legend
    (2, 1, false, tr_later("Bottom center, inside")),
    // i18n: a place of a chart's legend
    (2, 2, false, tr_later("Bottom right, inside")),
    // i18n: a place of a chart's legend: left of the plot, at its top
    (0, 0, true, tr_later("Top left, outside")),
    // i18n: a place of a chart's legend: above the plot
    (0, 1, true, tr_later("Top center, outside")),
    // i18n: a place of a chart's legend: right of the plot, at its top
    (0, 2, true, tr_later("Top right, outside")),
    // i18n: a place of a chart's legend: left of the plot, halfway down
    (1, 0, true, tr_later("Middle left, outside")),
    // i18n: a place of a chart's legend: right of the plot, halfway down
    (1, 2, true, tr_later("Middle right, outside")),
    // i18n: a place of a chart's legend: left of the plot, at its bottom
    (2, 0, true, tr_later("Bottom left, outside")),
    // i18n: a place of a chart's legend: below the plot
    (2, 1, true, tr_later("Bottom center, outside")),
    // i18n: a place of a chart's legend: right of the plot, at its bottom
    (2, 2, true, tr_later("Bottom right, outside")),
];

const ROWS: [&str; 3] = ["top", "middle", "bottom"];
const COLUMNS: [&str; 3] = ["left", "centre", "right"];

impl LegendAt {
    pub fn place(self) -> usize {
        LEGEND_PLACES
            .iter()
            .position(|&(row, column, outside, _)| {
                (row, column, outside) == (self.row, self.column, self.outside)
            })
            .unwrap_or(2)
    }

    pub fn at_place(place: usize) -> Option<Self> {
        LEGEND_PLACES
            .get(place)
            .map(|&(row, column, outside, _)| Self {
                row,
                column,
                outside,
            })
    }

    fn name(self) -> String {
        format!(
            "{}-{}-{}",
            ROWS[usize::from(self.row.min(2))],
            COLUMNS[usize::from(self.column.min(2))],
            if self.outside { "outside" } else { "inside" }
        )
    }

    fn named(name: &str) -> Option<Self> {
        let mut parts = name.split('-');
        let (row, column) = (parts.next()?, parts.next()?);
        let row = ROWS.iter().position(|known| *known == row)?;
        let column = COLUMNS.iter().position(|known| *known == column)?;
        let outside = match parts.next()? {
            "outside" => true,
            "inside" => false,
            _ => return None,
        };
        let at = Self {
            row: row as u8,
            column: column as u8,
            outside,
        };
        LEGEND_PLACES
            .iter()
            .any(|&(row, column, outside, _)| {
                (row, column, outside) == (at.row, at.column, at.outside)
            })
            .then_some(at)
    }
}

impl Serialize for LegendAt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for LegendAt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(Self::named(&name).unwrap_or_default())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Setup {
    pub title: String,
    pub stacked: bool,
    pub legend: bool,
    pub legend_width: u16,
    pub legend_at: LegendAt,
    pub time_axis: Axis,
    pub value_axes: Vec<ValueAxis>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            title: String::new(),
            stacked: false,
            legend: true,
            legend_width: 0,
            legend_at: LegendAt::default(),
            time_axis: Axis::default(),
            value_axes: Vec::new(),
        }
    }
}

impl Setup {
    pub fn value_axis(&self, unit: &str) -> Axis {
        self.value_axes
            .iter()
            .find(|axis| axis.unit == unit)
            .map(|axis| axis.axis.clone())
            .unwrap_or_default()
    }

    pub fn value_axis_mut(&mut self, unit: &str) -> &mut Axis {
        let place = match self.value_axes.iter().position(|axis| axis.unit == unit) {
            Some(place) => place,
            None => {
                self.value_axes.push(ValueAxis {
                    unit: unit.to_string(),
                    axis: Axis::default(),
                });
                self.value_axes.len() - 1
            }
        };
        &mut self.value_axes[place].axis
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Mark {
    Across {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default)]
        level: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f64>,
    },
    Down {
        time: f64,
    },
    Note {
        time: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default)]
        level: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f64>,
        text: String,
    },
}

pub fn unit_kind(unit: &str) -> String {
    match unit {
        "°C" | "°F" | "K" => "temperature".to_string(),
        "l/h" | "l/m" | "l/min" | "g/h" | "g/m" | "gal/h" | "gal/min" => "flow".to_string(),
        "" => "number".to_string(),
        unit => unit.to_string(),
    }
}

pub struct Label<'a> {
    pub name: &'a str,
    pub code: Option<&'a str>,
}

impl Label<'_> {
    pub fn legend(
        &self,
        reading: Option<f32>,
        decimals: usize,
        unit: &str,
        width: f32,
    ) -> (String, String) {
        let value = reading.map_or_else(
            || "- - -".to_string(),
            |value| with_unit(f64::from(value), decimals, unit),
        );
        let name = self.text();
        if let Some(code) = self.code
            && likely_width(name.chars().count(), 12.0) > width - 34.0
        {
            return (self.name.to_owned(), format!("{value} · {code}"));
        }
        (name, value)
    }

    pub fn text(&self) -> String {
        match self.code {
            Some(code) => format!("{} · {code}", self.name),
            None => self.name.to_owned(),
        }
    }
}

pub struct Line<'a> {
    pub series: &'a Series,
    pub label: Label<'a>,
    pub data: Option<&'a LogSeries>,
    pub unit: &'a str,
    pub decimals: usize,
    pub colour: Colour,
    pub interval: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Ink {
    pub ground: Option<Colour>,
    pub text: Colour,
    pub dim: Colour,
    pub grid: Colour,
    pub minor_grid: Colour,
    pub axis: Colour,
    pub legend: Colour,
    pub legend_edge: Colour,
    pub mark: Colour,
    pub on_mark: Colour,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub time: Option<(f64, f64)>,
    pub values: Vec<(String, (f64, f64))>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub unit: String,
    pub top: f32,
    pub height: f32,
    pub low: f64,
    pub high: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Figure {
    pub prims: Vec<Prim>,
    pub plot: (f32, f32, f32, f32),
    pub legend: (f32, f32, f32, f32),
    pub time: (f64, f64),
    pub axes: Vec<Drawn>,
    pub notes: Vec<Option<(f32, f32)>>,
}

impl Figure {
    /// Where a point of a line with this unit is drawn, if it is in sight.
    pub fn place_of(&self, unit: &str, (time, value): (f64, f64)) -> Option<(f32, f32)> {
        let axis = self.axes.iter().find(|axis| axis.unit == unit)?;
        let along = (time - self.time.0) / (self.time.1 - self.time.0);
        let down = (axis.high - value) / (axis.high - axis.low);
        ((0.0..=1.0).contains(&along) && (0.0..=1.0).contains(&down)).then(|| {
            let (x, y, width, _) = self.plot;
            (
                x + along as f32 * width,
                y + axis.top + down as f32 * axis.height,
            )
        })
    }

    pub fn time_at(&self, along: f64) -> f64 {
        self.time.0 + along * (self.time.1 - self.time.0)
    }

    pub fn value_at(&self, axis: usize, down: f64) -> Option<f64> {
        let axis = self.axes.get(axis)?;
        let fraction =
            (down * f64::from(self.plot.3) - f64::from(axis.top)) / f64::from(axis.height);
        Some(axis.high - fraction * (axis.high - axis.low))
    }
}

pub struct Ask<'a> {
    pub view: &'a View,
    pub size: (f32, f32),
    pub ink: Ink,
    pub pointer: Option<f64>,
    pub empty_time: (f64, f64),
    pub note_texts: bool,
}

fn words(text: &str, area: (f32, f32, f32, f32), size: f32, colour: Colour) -> Prim {
    words_at(text, area, size, colour, (Align::Start, Align::Centre), 0)
}

fn words_at(
    text: &str,
    area: (f32, f32, f32, f32),
    size: f32,
    colour: Colour,
    (across, down): (Align, Align),
    turns: u8,
) -> Prim {
    Prim {
        x: area.0,
        y: area.1,
        w: area.2.max(0.0),
        h: area.3.max(0.0),
        shape: Shape::Text {
            text: text.to_string(),
            size,
            bold: false,
            wrap: false,
            across,
            down,
            turns,
            face: Face::default(),
        },
        fill: Some(Brush::Solid(colour)),
        stroke: None,
        stroke_width: 0.0,
        radius: 0.0,
        motion: Motion::Still,
    }
}

fn block(area: (f32, f32, f32, f32), fill: Option<Colour>, stroke: Option<Colour>) -> Prim {
    Prim {
        x: area.0,
        y: area.1,
        w: area.2.max(0.0),
        h: area.3.max(0.0),
        shape: Shape::Rectangle,
        fill: fill.map(Brush::Solid),
        stroke: stroke.map(Brush::Solid),
        stroke_width: if stroke.is_some() { 1.0 } else { 0.0 },
        radius: 0.0,
        motion: Motion::Still,
    }
}

fn path(
    area: (f32, f32, f32, f32),
    commands: String,
    fill: Option<Colour>,
    stroke: Option<(Colour, f32)>,
) -> Prim {
    Prim {
        x: area.0,
        y: area.1,
        w: area.2.max(0.0),
        h: area.3.max(0.0),
        shape: Shape::Outline(commands),
        fill: fill.map(Brush::Solid),
        stroke: stroke.map(|(colour, _)| Brush::Solid(colour)),
        stroke_width: stroke.map_or(0.0, |(_, width)| width),
        radius: 0.0,
        motion: Motion::Still,
    }
}

pub fn round_step(wanted: f64) -> f64 {
    let wanted = wanted.abs().max(1e-9);
    let magnitude = 10f64.powf(wanted.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * magnitude)
        .find(|&step| step >= wanted * 0.999)
        .unwrap_or(10.0 * magnitude)
}

fn decimals_of(step: f64) -> usize {
    (0..6)
        .find(|&decimals| {
            let scaled = step * 10f64.powi(decimals as i32);
            (scaled - scaled.round()).abs() < 1e-6
        })
        .unwrap_or(6)
}

struct Range {
    kind: String,
    axis: Axis,
    low: f64,
    high: f64,
    step: f64,
    numbers: Vec<(f64, String)>,
    title: String,
    values_w: f32,
    title_w: f32,
}

pub fn auto_range(low: f64, high: f64, ticks: f64) -> (f64, f64, f64) {
    let (mut low, mut high) = (low.min(high), low.max(high));
    if (high - low).abs() < 1e-9 {
        let room = if low.abs() < 1e-9 {
            1.0
        } else {
            low.abs() * 0.1
        };
        low -= room;
        high += room;
    }
    let step = round_step((high - low) / ticks.max(1.0));
    let low = (low / step).floor() * step;
    let mut high = (high / step).ceil() * step;
    if high <= low {
        high = low + step;
    }
    (low, high, step)
}

const TIME_STEPS: [u64; 22] = [
    1,
    2,
    5,
    10,
    15,
    30,
    60,
    120,
    300,
    600,
    900,
    1800,
    HOUR,
    2 * HOUR,
    3 * HOUR,
    6 * HOUR,
    12 * HOUR,
    DAY,
    2 * DAY,
    7 * DAY,
    14 * DAY,
    30 * DAY,
];

fn time_step(span: f64, room: f64) -> u64 {
    TIME_STEPS
        .into_iter()
        .find(|&step| span / step as f64 <= room.max(1.0))
        .unwrap_or(90 * DAY)
}

fn time_mark(seconds: f64, step: u64, span: f64, halves: Option<&[String; 2]>) -> String {
    use chrono::Timelike as _;

    let Some(time) = chrono::DateTime::from_timestamp(seconds.round() as i64, 0) else {
        return String::new();
    };
    let time = time.with_timezone(&chrono::Local);
    if step < 60 {
        clock_text(time.num_seconds_from_midnight(), halves)
    } else {
        label_of(&time, span > DAY as f64, halves)
    }
}

pub fn time_label(seconds: u64, with_date: bool) -> String {
    let Some(time) = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
    else {
        return String::new();
    };
    label_of(
        &time.with_timezone(&chrono::Local),
        with_date,
        day_halves().as_ref(),
    )
}

fn label_of(
    time: &chrono::DateTime<chrono::Local>,
    with_date: bool,
    halves: Option<&[String; 2]>,
) -> String {
    use chrono::{Datelike as _, Timelike as _};

    let clock = short_clock_text(time.num_seconds_from_midnight(), halves);
    if with_date {
        // i18n: a day with its time of day where room is short, as in "Nov 25 15:04" or "Nov 25 3:04 PM":
        // i18n: {0} is the month, shortened, {1} the day of the month, {2} the time of day
        trf(
            "{0} {1} {2}",
            &[&short_month(time.month0()), &time.day(), &clock],
        )
    } else {
        clock
    }
}

fn short_month(month: u32) -> String {
    match month {
        0 => trc("month, shortened", "Jan"),
        1 => trc("month, shortened", "Feb"),
        2 => trc("month, shortened", "Mar"),
        3 => trc("month, shortened", "Apr"),
        4 => trc("month, shortened", "May"),
        5 => trc("month, shortened", "Jun"),
        6 => trc("month, shortened", "Jul"),
        7 => trc("month, shortened", "Aug"),
        8 => trc("month, shortened", "Sep"),
        9 => trc("month, shortened", "Oct"),
        10 => trc("month, shortened", "Nov"),
        _ => trc("month, shortened", "Dec"),
    }
}

pub fn with_unit(value: f64, decimals: usize, unit: &str) -> String {
    if unit.is_empty() {
        format!("{value:.decimals$}")
    } else {
        format!("{value:.decimals$} {unit}")
    }
}

pub fn runs(series: &LogSeries, gaps: Gaps, interval: u32) -> Vec<Vec<(f64, f64)>> {
    let bridge = match gaps {
        Gaps::Fill => usize::MAX,
        Gaps::Hide => {
            (2.5 * f64::from(interval.max(1)) / series.step.max(1) as f64).floor() as usize
        }
    };
    let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut current = Vec::new();
    let mut empty = 0usize;
    for (step, value) in series.values.iter().enumerate() {
        let Some(value) = value else {
            if series.rows.get(step).copied().unwrap_or(false) {
                continue;
            }
            empty += 1;
            if empty > bridge && !current.is_empty() {
                runs.push(std::mem::take(&mut current));
            }
            continue;
        };
        empty = 0;
        let time = series.start as f64 + (step as f64 + 0.5) * series.step as f64;
        current.push((time, f64::from(*value)));
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

fn cut_to(run: &[(f64, f64)], from: f64, to: f64) -> Vec<(f64, f64)> {
    let mut cut = Vec::new();
    for (index, &(time, value)) in run.iter().enumerate() {
        if let Some(&(before, then)) = index.checked_sub(1).and_then(|index| run.get(index)) {
            for edge in [from, to] {
                if (before < edge && time > edge) || (before > edge && time < edge) {
                    let along = (edge - before) / (time - before);
                    cut.push((edge, then + along * (value - then)));
                }
            }
        }
        if (from..=to).contains(&time) {
            cut.push((time, value));
        }
    }
    cut
}

fn clip_down(a: (f32, f32), b: (f32, f32), height: f32) -> Option<((f32, f32), (f32, f32))> {
    let (mut t0, mut t1) = (0f32, 1f32);
    let dy = b.1 - a.1;
    for (p, q) in [(-dy, a.1), (dy, height - a.1)] {
        if p.abs() < 1e-9 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f32| (a.0 + t * (b.0 - a.0), a.1 + t * dy);
    Some((at(t0), at(t1)))
}

pub fn line_commands(points: &[(f32, f32)], height: f32) -> String {
    let mut commands = String::new();
    if let [only] = points {
        if (0.0..=height).contains(&only.1) {
            let _ = write!(
                commands,
                "M{:.1} {:.1} L{:.1} {:.1} ",
                only.0,
                only.1,
                only.0 + 1.5,
                only.1
            );
        }
        return commands;
    }
    let mut pen: Option<(f32, f32)> = None;
    for pair in points.windows(2) {
        let Some((from, to)) = clip_down(pair[0], pair[1], height) else {
            pen = None;
            continue;
        };
        let joined =
            pen.is_some_and(|pen| (pen.0 - from.0).abs() < 0.01 && (pen.1 - from.1).abs() < 0.01);
        if !joined {
            let _ = write!(commands, "M{:.1} {:.1} ", from.0, from.1);
        }
        let _ = write!(commands, "L{:.1} {:.1} ", to.0, to.1);
        pen = if (to.0 - pair[1].0).abs() < 0.01 && (to.1 - pair[1].1).abs() < 0.01 {
            Some(to)
        } else {
            None
        };
    }
    commands
}

fn area_commands(points: &[(f32, f32)], base: f32, height: f32) -> String {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return String::new();
    };
    let base = base.clamp(0.0, height);
    let mut commands = format!("M{:.1} {base:.1} ", first.0);
    for point in points {
        let _ = write!(
            commands,
            "L{:.1} {:.1} ",
            point.0,
            point.1.clamp(0.0, height)
        );
    }
    let _ = write!(commands, "L{:.1} {base:.1} Z", last.0);
    commands
}

/// The logged point nearest to a time, or the last one.
pub fn point_at(series: &LogSeries, time: Option<f64>) -> Option<(f64, f64)> {
    let step = series.step.max(1) as f64;
    let start = series.start as f64;
    let point = |index: usize| {
        let value = series.values.get(index).copied().flatten()?;
        Some((start + (index as f64 + 0.5) * step, f64::from(value)))
    };
    let Some(time) = time else {
        return (0..series.values.len()).rev().find_map(point);
    };
    let place = ((time - start) / step).floor();
    if place < -2.0 || place > series.values.len() as f64 + 1.0 {
        return None;
    }
    [0, -1, 1, -2, 2]
        .into_iter()
        .find_map(|off| usize::try_from(place as i64 + off).ok().and_then(point))
}

pub fn figure(setup: &Setup, lines: &[Line], marks: &[Mark], ask: &Ask) -> Figure {
    let (width, height) = ask.size;
    let ink = ask.ink;
    let mut figure = Figure {
        notes: vec![None; marks.len()],
        ..Figure::default()
    };
    let prims = &mut figure.prims;
    if let Some(ground) = ink.ground {
        prims.push(block((0.0, 0.0, width, height), Some(ground), None));
    }

    let mut read: Option<(f64, f64)> = None;
    for line in lines {
        let Some(data) = line.data else { continue };
        let first = data.values.iter().position(Option::is_some);
        let last = data.values.iter().rposition(Option::is_some);
        if let (Some(first), Some(last)) = (first, last) {
            let from = data.start as f64 + first as f64 * data.step as f64;
            let to = data.start as f64 + (last + 1) as f64 * data.step as f64;
            read = Some(read.map_or((from, to), |(a, b)| (a.min(from), b.max(to))));
        }
    }
    let (from, mut to) = ask.view.time.or(read).unwrap_or(ask.empty_time);
    if to - from < 1.0 {
        to = from + 1.0;
    }
    figure.time = (from, to);

    let mut kinds: Vec<(String, &str)> = Vec::new();
    for line in lines {
        let kind = unit_kind(line.unit);
        if !kinds.iter().any(|(known, _)| *known == kind) {
            kinds.push((kind, line.unit));
        }
    }

    let pad = 8.0;
    let mut top = pad;
    let mut bottom = height - pad;
    let mut left = pad;
    let mut right = width - pad;
    if !setup.title.is_empty() {
        top += 24.0;
    }
    let legend_width = if setup.legend_width == 0 {
        (width * 0.4).clamp(90.0, 260.0)
    } else {
        f32::from(setup.legend_width).clamp(90.0, (width * 0.55).max(90.0))
    };
    let legend_rows: Vec<(String, String, Colour)> = lines
        .iter()
        .map(|line| {
            let reading = line
                .data
                .and_then(|data| point_at(data, ask.pointer))
                .map(|(_, value)| value as f32);
            let (name, value) = line
                .label
                .legend(reading, line.decimals, line.unit, legend_width);
            (name, value, line.colour)
        })
        .collect();
    let row_height = 30.0;
    let legend_size = {
        let widest = legend_rows
            .iter()
            .map(|(name, value, _)| {
                likely_width(name.chars().count(), 12.0)
                    .max(likely_width(value.chars().count(), 11.0))
            })
            .fold(0f32, f32::max);
        (
            if setup.legend_width == 0 {
                (widest + 34.0).clamp(90.0, legend_width)
            } else {
                legend_width
            },
            (legend_rows.len() as f32 * row_height + 8.0).min(
                if setup.legend_at.outside && setup.legend_at.column == 1 {
                    height * 0.4
                } else {
                    (bottom - top - 50.0).max(0.0)
                },
            ),
        )
    };
    let legend = setup.legend && !legend_rows.is_empty() && legend_size.1 >= row_height;
    let at = setup.legend_at;
    if legend && at.outside {
        match at.column {
            0 => left += legend_size.0 + 8.0,
            2 => right -= legend_size.0 + 8.0,
            _ if at.row == 0 => top += legend_size.1 + 6.0,
            _ => bottom -= legend_size.1 + 6.0,
        }
    }
    let time_axis = &setup.time_axis;
    let time_title = time_axis.title.clone().unwrap_or_default();
    if time_axis.values {
        bottom -= 18.0;
    }
    if !time_title.is_empty() {
        bottom -= 18.0;
    }

    let plot_h = (bottom - top).max(1.0);
    let stacked = setup.stacked && kinds.len() > 1;
    let count = if stacked { kinds.len() } else { 1 };
    let gap = if stacked {
        (plot_h / count as f32 * 0.4).min(18.0)
    } else {
        0.0
    };
    let band_h = (plot_h - gap * (count - 1) as f32) / count as f32;
    let band_y = |index: usize| {
        if stacked {
            index as f32 * (band_h + gap)
        } else {
            0.0
        }
    };
    let ticks = (band_h / 45.0).clamp(1.0, 8.0) as f64;
    let mut ranges: Vec<Range> = Vec::new();
    for (kind, unit) in &kinds {
        let axis = setup.value_axis(kind);
        let zoomed = ask
            .view
            .values
            .iter()
            .find(|(known, _)| known == kind)
            .map(|(_, range)| *range);
        let (low, high, step) = if let Some((low, high)) = zoomed {
            (low, high, round_step((high - low).abs() / ticks))
        } else if !axis.auto && axis.high > axis.low {
            (
                axis.low,
                axis.high,
                round_step((axis.high - axis.low) / ticks),
            )
        } else {
            let mut seen: Option<(f64, f64)> = None;
            for line in lines.iter().filter(|line| unit_kind(line.unit) == *kind) {
                let Some(data) = line.data else { continue };
                for run in runs(data, Gaps::Fill, line.interval) {
                    for (_, value) in cut_to(&run, from, to) {
                        seen = Some(
                            seen.map_or((value, value), |(a, b)| (a.min(value), b.max(value))),
                        );
                    }
                }
                if line.series.fill {
                    seen = seen.map(|(a, b)| (a.min(0.0), b.max(0.0)));
                }
            }
            let (low, high) = seen.unwrap_or((0.0, 1.0));
            auto_range(low, high, ticks)
        };
        let decimals = decimals_of(step);
        let mut numbers = Vec::new();
        if step > 0.0 && high > low {
            let first = (low / step - 1e-9).ceil() as i64;
            let last = (high / step + 1e-9).floor() as i64;
            for place in first..=last.min(first + 40) {
                let value = place as f64 * step;
                numbers.push((value, format!("{value:.decimals$}")));
            }
        }
        let values_w = if axis.values {
            numbers
                .iter()
                .map(|(_, text)| likely_width(text.chars().count(), 10.0))
                .fold(0f32, f32::max)
                + 10.0
        } else {
            0.0
        };
        let title = axis.title.clone().unwrap_or_else(|| unit.to_string());
        let title_w = if title.is_empty() { 0.0 } else { 18.0 };
        ranges.push(Range {
            kind: kind.clone(),
            axis,
            low,
            high,
            step,
            numbers,
            title,
            values_w,
            title_w,
        });
    }
    let margin = |range: &Range| (range.values_w + range.title_w).max(4.0);
    if stacked {
        left += ranges.iter().map(margin).fold(4.0, f32::max);
    } else {
        left += ranges.first().map_or(4.0, margin);
        right -= ranges.iter().skip(1).map(margin).sum::<f32>();
    }
    let plot = (left, top, (right - left).max(1.0), plot_h);
    figure.plot = plot;
    let (px, py, pw, ph) = plot;
    figure.axes = ranges
        .iter()
        .enumerate()
        .map(|(index, range)| Drawn {
            top: band_y(index),
            height: band_h,
            unit: range.kind.clone(),
            low: range.low,
            high: range.high,
        })
        .collect();
    if pw < 4.0 || ph < 4.0 {
        return figure;
    }
    let x_of = |time: f64| ((time - from) / (to - from)) as f32 * pw;
    let y_of =
        |value: f64, low: f64, high: f64| (1.0 - (value - low) / (high - low)) as f32 * band_h;

    let span = to - from;
    let halves = day_halves();
    // The names of the halves of the day are long in some languages.
    let longest = halves.iter().flatten().map(|name| name.chars().count() + 1);
    let slot = (likely_width(12 + longest.max().unwrap_or(0), 10.0) + 4.0).max(90.0);
    let step = time_step(span, (pw / slot) as f64);
    let offset = chrono::DateTime::from_timestamp(from as i64, 0).map_or(0, |time| {
        use chrono::Offset as _;
        i64::from(
            time.with_timezone(&chrono::Local)
                .offset()
                .fix()
                .local_minus_utc(),
        )
    });
    let marks_of = |step: u64| -> Vec<f64> {
        let step = step as i64;
        let shift = if step >= DAY as i64 { offset } else { 0 };
        let first = ((from as i64 + shift) as f64 / step as f64).ceil() as i64 * step - shift;
        (0..400)
            .map(|place| (first + place * step) as f64)
            .take_while(|&time| time <= to)
            .collect()
    };
    let minor_step = match step {
        1 => 1,
        step if step % 5 == 0 && step < DAY => step / 5,
        step => (step / 2).max(1),
    };
    let mut minor = String::new();
    let mut major = String::new();
    if time_axis.minor_grid {
        for time in marks_of(minor_step) {
            let x = x_of(time);
            let _ = write!(minor, "M{x:.1} 0 L{x:.1} {ph:.1} ");
        }
    }
    if time_axis.major_grid {
        for time in marks_of(step) {
            let x = x_of(time);
            let _ = write!(major, "M{x:.1} 0 L{x:.1} {ph:.1} ");
        }
    }
    for (index, range) in ranges.iter().enumerate() {
        let start = band_y(index);
        let (low, high, step) = (range.low, range.high, range.step);
        if range.axis.minor_grid && step > 0.0 {
            let mantissa = step / 10f64.powf(step.log10().floor());
            let minor_step = step
                / if (mantissa - 2.0).abs() < 1e-6 {
                    4.0
                } else {
                    5.0
                };
            let first = (low / minor_step - 1e-9).ceil() as i64;
            let last = (high / minor_step + 1e-9).floor() as i64;
            for place in first..=last.min(first + 400) {
                let y = start + y_of(place as f64 * minor_step, low, high);
                let _ = write!(minor, "M0 {y:.1} L{pw:.1} {y:.1} ");
            }
        }
        if range.axis.major_grid {
            for (value, _) in &range.numbers {
                let y = start + y_of(*value, low, high);
                let _ = write!(major, "M0 {y:.1} L{pw:.1} {y:.1} ");
            }
        }
    }
    if !minor.is_empty() {
        prims.push(path(plot, minor, None, Some((ink.minor_grid, 1.0))));
    }
    if !major.is_empty() {
        prims.push(path(plot, major, None, Some((ink.grid, 1.0))));
    }

    let mut strokes = Vec::new();
    for line in lines {
        let Some(data) = line.data else { continue };
        let kind = unit_kind(line.unit);
        let Some(index) = ranges.iter().position(|range| range.kind == kind) else {
            continue;
        };
        let range = &ranges[index];
        let plot = (px, py + band_y(index), pw, band_h);
        let (low, high) = (range.low, range.high);
        let mut commands = String::new();
        let mut area = String::new();
        for run in runs(data, line.series.gaps, line.interval) {
            let points: Vec<(f32, f32)> = cut_to(&run, from, to)
                .into_iter()
                .map(|(time, value)| (x_of(time), y_of(value, low, high)))
                .collect();
            commands.push_str(&line_commands(&points, band_h));
            if line.series.fill && points.len() > 1 {
                area.push_str(&area_commands(&points, y_of(0.0, low, high), band_h));
                area.push(' ');
            }
        }
        if !area.is_empty() {
            let fill = line.series.fill_colour.unwrap_or(line.colour.faded(0.22));
            prims.push(path(plot, area, Some(fill), None));
        }
        if !commands.is_empty() {
            strokes.push(path(
                plot,
                commands,
                None,
                Some((
                    line.colour,
                    line.series.thickness.clamp(THICKNESS.0, THICKNESS.1),
                )),
            ));
        }
    }
    prims.append(&mut strokes);

    prims.push(block((px, py + ph - 1.0, pw, 1.0), Some(ink.axis), None));
    if !ranges.is_empty() {
        prims.push(block((px, py, 1.0, ph), Some(ink.axis), None));
    }
    if ranges.len() > 1 {
        prims.push(block((px + pw - 1.0, py, 1.0, ph), Some(ink.axis), None));
    }

    if time_axis.values {
        for time in marks_of(step) {
            let x = px + x_of(time);
            let text = time_mark(time, step, span, halves.as_ref());
            let half = likely_width(text.chars().count(), 10.0) / 2.0 + 2.0;
            let room_left = if ranges.is_empty() { pad } else { px };
            let room_right = if ranges.len() > 1 {
                px + pw
            } else {
                width - pad
            };
            if x - half < room_left || x + half > room_right {
                continue;
            }
            prims.push(words_at(
                &text,
                (x - slot / 2.0 - 5.0, py + ph + 3.0, slot + 10.0, 14.0),
                10.0,
                ink.text,
                (Align::Centre, Align::Start),
                0,
            ));
        }
    }
    if !time_title.is_empty() {
        let y = py + ph + if time_axis.values { 20.0 } else { 3.0 };
        prims.push(words_at(
            &time_title,
            (px, y, pw, 15.0),
            11.0,
            ink.text,
            (Align::Centre, Align::Start),
            0,
        ));
    }

    let mut beside = px + pw;
    for (place, range) in ranges.iter().enumerate() {
        let on_left = stacked || place == 0;
        let py = py + band_y(place);
        let ph = band_h;
        if stacked && place > 0 {
            prims.push(block((px, py - gap / 2.0, pw, 1.0), Some(ink.axis), None));
        }
        if range.axis.values {
            let mut previous = f32::INFINITY;
            for (value, text) in &range.numbers {
                let y = py + y_of(*value, range.low, range.high);
                if previous - y < 14.0 {
                    continue;
                }
                previous = y;
                let (x, across) = if on_left {
                    (px - range.values_w, Align::End)
                } else {
                    (beside + 5.0, Align::Start)
                };
                prims.push(words_at(
                    text,
                    (x, y - 7.0, range.values_w - 5.0, 14.0),
                    10.0,
                    ink.text,
                    (across, Align::Centre),
                    0,
                ));
            }
        }
        if !range.title.is_empty() {
            let x = if on_left {
                px - range.values_w - range.title_w
            } else {
                beside + range.values_w + 2.0
            };
            prims.push(words_at(
                &range.title,
                (x, py, 16.0, ph),
                11.0,
                ink.text,
                (Align::Centre, Align::Centre),
                if on_left { 3 } else { 1 },
            ));
        }
        if !on_left {
            beside += range.values_w + range.title_w;
        }
    }

    if !setup.title.is_empty() {
        prims.push(words_at(
            &setup.title,
            (px, pad, pw, 20.0),
            14.0,
            ink.text,
            (Align::Centre, Align::Centre),
            0,
        ));
    }

    let place_of = |level: f32, value: Option<f64>, unit: &Option<String>| {
        let index = match unit {
            Some(kind) => ranges.iter().position(|range| range.kind == *kind)?,
            None => 0,
        };
        let Some(range) = ranges.get(index) else {
            return Some((level * ph, None));
        };
        let shown = value.unwrap_or(range.high - f64::from(level) * (range.high - range.low));
        let y = y_of(shown, range.low, range.high);
        (0.0..=band_h)
            .contains(&y)
            .then_some((band_y(index) + y, Some((shown, range.step))))
    };
    for (index, mark) in marks.iter().enumerate() {
        match mark {
            Mark::Across { level, value, unit } => {
                let Some((y, label)) = place_of(*level, *value, unit) else {
                    continue;
                };
                figure.notes[index] = Some((px, py + y));
                prims.push(block((px, py + y, pw, 1.0), Some(ink.mark), None));
                if let Some((shown, step)) = label {
                    let text = format!("{shown:.*}", decimals_of(step / 10.0).min(3));
                    let wide = likely_width(text.chars().count(), 10.0) + 8.0;
                    let mut tag =
                        block((px - wide, py + y - 8.0, wide, 16.0), Some(ink.mark), None);
                    tag.radius = 2.0;
                    prims.push(tag);
                    prims.push(words_at(
                        &text,
                        (px - wide, py + y - 8.0, wide, 16.0),
                        10.0,
                        ink.on_mark,
                        (Align::Centre, Align::Centre),
                        0,
                    ));
                }
            }
            Mark::Down { time } => {
                if !(from..=to).contains(time) {
                    continue;
                }
                let x = x_of(*time);
                figure.notes[index] = Some((px + x, py));
                prims.push(block((px + x, py, 1.0, ph), Some(ink.mark), None));
                let text = time_mark(*time, step.max(60), span, halves.as_ref());
                let wide = likely_width(text.chars().count(), 10.0) + 8.0;
                let mut tag = block(
                    (px + x - wide / 2.0, py + ph + 1.0, wide, 16.0),
                    Some(ink.mark),
                    None,
                );
                tag.radius = 2.0;
                prims.push(tag);
                prims.push(words_at(
                    &text,
                    (px + x - wide / 2.0, py + ph + 1.0, wide, 16.0),
                    10.0,
                    ink.on_mark,
                    (Align::Centre, Align::Centre),
                    0,
                ));
            }
            Mark::Note {
                time,
                level,
                value,
                text,
                unit,
            } => {
                let Some((y, _)) = place_of(*level, *value, unit) else {
                    continue;
                };
                if !(from..=to).contains(time) || !(0.0..=ph).contains(&y) {
                    continue;
                }
                let x = x_of(*time);
                figure.notes[index] = Some((px + x, py + y));
                let mut dot = block((px + x - 4.0, py + y - 4.0, 8.0, 8.0), Some(ink.mark), None);
                dot.radius = 4.0;
                dot.shape = Shape::Ellipse;
                prims.push(dot);
                if ask.note_texts && !text.is_empty() {
                    let wide = (likely_width(text.chars().count(), 11.0) + 10.0).min(pw);
                    let x = (px + x + 8.0).min(px + pw - wide);
                    let y = (py + y - 22.0).max(py);
                    let mut back = block((x, y, wide, 18.0), Some(ink.legend), Some(ink.mark));
                    back.radius = 3.0;
                    prims.push(back);
                    prims.push(words_at(
                        text,
                        (x + 5.0, y, wide - 10.0, 18.0),
                        11.0,
                        ink.text,
                        (Align::Start, Align::Centre),
                        0,
                    ));
                }
            }
        }
    }

    if legend {
        let (lw, lh) = legend_size;
        let x = if at.outside {
            match at.column {
                0 => pad,
                2 => width - pad - lw,
                _ => px + (pw - lw) / 2.0,
            }
        } else {
            match at.column {
                0 => px + 6.0,
                2 => px + pw - lw - 6.0,
                _ => px + (pw - lw) / 2.0,
            }
        };
        let y = if at.outside && at.column == 1 {
            if at.row == 0 {
                top - lh - 6.0
            } else {
                height - pad - lh
            }
        } else {
            let inset = if at.outside { 0.0 } else { 6.0 };
            match at.row {
                0 => py + inset,
                1 => py + (ph - lh) / 2.0,
                _ => py + ph - lh - inset,
            }
        };
        // Analysis scrolls the legend independently of the plotted paths.
        if !ask.note_texts {
            figure.legend = (x, y, lw, lh);
            return figure;
        }
        let mut back = block((x, y, lw, lh), Some(ink.legend), Some(ink.legend_edge));
        back.radius = 4.0;
        prims.push(back);
        for (place, (name, value, colour)) in legend_rows.iter().enumerate() {
            let row_y = y + 4.0 + place as f32 * row_height;
            if row_y + row_height > y + lh {
                break;
            }
            prims.push(block(
                (x + 8.0, row_y + 7.0, 14.0, 3.0),
                Some(*colour),
                None,
            ));
            prims.push(words(
                (name).as_str(),
                (x + 28.0, row_y, lw - 34.0, 16.0),
                12.0,
                ink.text,
            ));
            prims.push(words(
                value,
                (x + 28.0, row_y + 14.0, lw - 34.0, 14.0),
                11.0,
                ink.dim,
            ));
        }
    }
    figure
}

pub fn legend_place_name(place: usize) -> &'static str {
    LEGEND_PLACES
        .get(place)
        .map_or("", |&(_, _, _, name)| tr_static(name))
}
