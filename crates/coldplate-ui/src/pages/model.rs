use std::collections::BTreeSet;

use coldplate_ipc::i18n::{tr, tr_static};
use coldplate_proto::quadro;
use serde::{Deserialize, Serialize};

use super::drawing::{
    Align, Compare, Condition, DEPTH, Kind, Motion, Node, Paint, Part, Track, is_default,
};
use super::palette::Colour;
use super::ring::{self, Blend, Cap, Stop};

pub const MOST_CODE: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct LayoutCode {
    pub text: String,
    pub size: f32,
    pub colour: Colour,
}

impl LayoutCode {
    pub const TEXT_SIZE: f32 = 12.0;
}

impl Default for LayoutCode {
    fn default() -> Self {
        Self {
            text: String::new(),
            size: Self::TEXT_SIZE,
            colour: Colour::WHITE,
        }
    }
}

fn one() -> f32 {
    1.0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_one(value: &f32) -> bool {
    (*value - 1.0).abs() < f32::EPSILON
}

fn normal() -> u16 {
    400
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_normal(value: &u16) -> bool {
    *value == 400
}

pub const RING_SPEED: f32 = 3.0;

fn ring_speed() -> f32 {
    RING_SPEED
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_ring_speed(value: &f32) -> bool {
    (*value - RING_SPEED).abs() < f32::EPSILON
}

pub const GRID: f32 = 5.0;

fn grid() -> f32 {
    GRID
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_grid(value: &f32) -> bool {
    (*value - GRID).abs() < f32::EPSILON
}

fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_yes(value: &bool) -> bool {
    *value
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_no(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    Headline,
    #[default]
    Text,
    Bar,
    Chart,
    Gauge,
}

impl Style {
    pub const ALL: [Self; 5] = [
        Self::Headline,
        Self::Text,
        Self::Bar,
        Self::Chart,
        Self::Gauge,
    ];

    pub fn name(self) -> &'static str {
        match self {
            // i18n: a way to show a value: its name and the value on one line
            Self::Headline => tr_static("Headline only"),
            Self::Text => tr_static("Text"),
            Self::Bar => tr_static("Bar graph"),
            Self::Chart => tr_static("Chart"),
            // i18n: a way to show a value: a dial with a needle
            Self::Gauge => tr_static("Gauge"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StatisticsPlace {
    #[default]
    Right,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChartRange {
    #[default]
    Manual,
    Auto,
    AtLeast,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub to: f32,
    pub colour: Colour,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Typeface {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub family: String,
    #[serde(skip_serializing_if = "is_no")]
    pub italic: bool,
}

impl Typeface {
    fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextFont {
    pub typeface: Typeface,
    pub weight: u16,
    pub size: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ValueLook {
    pub style: Style,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub show_title: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    pub size: f32,
    pub colour: Colour,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub family: String,
    #[serde(skip_serializing_if = "is_no")]
    pub italic: bool,
    pub weight: u16,
    pub background: Colour,
    pub statistics: bool,
    pub statistics_place: StatisticsPlace,
    pub statistics_size: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statistics_weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statistics_typeface: Option<Typeface>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statistics_colour: Option<Colour>,
    pub low: f64,
    pub high: f64,
    pub grow: bool,
    pub range: ChartRange,
    pub smallest: f64,
    pub minutes: u16,
    pub line: Colour,
    pub line_width: f32,
    pub area: [Colour; 2],
    #[serde(default = "yes")]
    pub area_blend: bool,
    pub x_axis: bool,
    pub y_axis: bool,
    pub x_labels: bool,
    #[serde(skip_serializing_if = "is_no")]
    pub staggered: bool,
    pub y_labels: bool,
    pub axis: Colour,
    pub axis_size: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis_weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis_typeface: Option<Typeface>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis_text: Option<Colour>,
    pub grid: Colour,
    pub upright: bool,
    pub steps: bool,
    pub bar_value: bool,
    pub thickness: f32,
    pub border: Colour,
    pub border_width: f32,
    pub bar_back: Colour,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<Band>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<Stop>,
    pub band_width: f32,
    pub marker: bool,
    pub marker_colour: Colour,
    pub marker_width: f32,
    pub needle: Colour,
    pub sweep: f32,
    pub major: f32,
    pub minor: f32,
}

impl Default for ValueLook {
    fn default() -> Self {
        Self {
            style: Style::Text,
            title: None,
            show_title: true,
            decimals: None,
            size: 22.0,
            colour: Colour::WHITE,
            family: String::new(),
            italic: false,
            weight: 400,
            background: CARD,
            statistics: false,
            statistics_place: StatisticsPlace::Right,
            statistics_size: 14.0,
            statistics_weight: None,
            statistics_typeface: None,
            statistics_colour: None,
            low: 0.0,
            high: 100.0,
            grow: true,
            range: ChartRange::Manual,
            smallest: 5.0,
            minutes: 15,
            line: SERIES[0],
            line_width: 2.0,
            area: [SERIES[0].faded(0.2), SERIES[0].faded(0.6)],
            area_blend: true,
            x_axis: true,
            y_axis: true,
            x_labels: false,
            staggered: false,
            y_labels: true,
            axis: Colour::rgb(0xAC_ACAC),
            axis_size: 12.0,
            axis_weight: None,
            axis_typeface: None,
            axis_text: None,
            grid: Colour(0x6C39_4751),
            upright: false,
            steps: false,
            bar_value: true,
            thickness: 25.0,
            border: BAR_BORDER,
            border_width: 2.0,
            bar_back: Colour::TRANSPARENT,
            bands: Vec::new(),
            stops: Vec::new(),
            band_width: 8.0,
            marker: true,
            marker_colour: Colour::rgb(0x46_82B4),
            marker_width: 5.0,
            needle: SERIES[1],
            sweep: 120.0,
            major: 20.0,
            minor: 10.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct RingLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub show_title: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    pub low: f64,
    pub high: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<Stop>,
    pub colour: Colour,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub track_stops: Vec<Stop>,
    pub track: Colour,
    pub show_track: bool,
    pub blend: Blend,
    pub cap: Cap,
    pub thickness: f32,
    pub start: f32,
    pub sweep: f32,
    pub animate: bool,
    #[serde(default = "ring_speed", skip_serializing_if = "is_ring_speed")]
    pub speed: f32,
    pub show_value: bool,
    pub value_size: f32,
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub value_weight: u16,
    #[serde(skip_serializing_if = "Typeface::is_plain")]
    pub value_typeface: Typeface,
    pub value_colour: Colour,
    pub value_offset: f32,
    pub show_unit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub unit_size: f32,
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub unit_weight: u16,
    #[serde(skip_serializing_if = "Typeface::is_plain")]
    pub unit_typeface: Typeface,
    pub unit_colour: Colour,
    pub unit_below: bool,
    pub unit_gap: f32,
    pub title_size: f32,
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub title_weight: u16,
    #[serde(skip_serializing_if = "Typeface::is_plain")]
    pub title_typeface: Typeface,
    pub title_colour: Colour,
    pub title_offset: f32,
    pub show_range: bool,
    pub range_size: f32,
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub range_weight: u16,
    #[serde(skip_serializing_if = "Typeface::is_plain")]
    pub range_typeface: Typeface,
    pub range_colour: Colour,
    pub range_offset: f32,
    pub range_gap: f32,
}

impl Default for RingLook {
    fn default() -> Self {
        Self {
            title: None,
            show_title: true,
            decimals: None,
            low: 0.0,
            high: 100.0,
            fixed: None,
            stops: Vec::new(),
            colour: SERIES[0],
            track_stops: Vec::new(),
            track: Colour::rgb(0x2C_3A49),
            show_track: true,
            blend: Blend::Gradient,
            cap: Cap::Round,
            thickness: 20.0,
            start: -150.0,
            sweep: 300.0,
            animate: true,
            speed: RING_SPEED,
            show_value: true,
            value_size: 30.0,
            value_weight: 400,
            value_typeface: Typeface::default(),
            value_colour: Colour::WHITE,
            value_offset: 2.0,
            show_unit: true,
            unit: None,
            unit_size: 22.0,
            unit_weight: 400,
            unit_typeface: Typeface::default(),
            unit_colour: Colour::WHITE,
            unit_below: false,
            unit_gap: 5.0,
            title_size: 16.0,
            title_weight: 400,
            title_typeface: Typeface::default(),
            title_colour: Colour::WHITE,
            title_offset: 32.0,
            show_range: true,
            range_size: 14.0,
            range_weight: 400,
            range_typeface: Typeface::default(),
            range_colour: Colour::WHITE,
            range_offset: 67.0,
            range_gap: 80.0,
        }
    }
}

pub fn ring_place(shown: f32) -> f32 {
    shown / 2.0 + 12.0
}

pub fn ring_place_shown(offset: f32) -> f32 {
    (offset - 12.0) * 2.0
}

impl RingLook {
    pub fn stack_texts(&mut self, w: f32) {
        let line = |shown: bool, size: f32| if shown { size * 1.3 } else { 0.0 };
        let value = line(self.show_value || self.show_unit, self.value_size);
        let title = line(self.show_title, self.title_size);
        let range = line(self.show_range, self.range_size);
        let top = -(value + title + range) / 2.0;
        self.value_offset = top + value / 2.0;
        self.title_offset = top + value + title / 2.0;
        self.range_offset = top + value + title + range / 2.0;
        self.range_gap = w * 0.2;
    }

    pub fn coloured() -> Self {
        Self {
            stops: ring::FOREGROUND.to_vec(),
            track_stops: ring::BACKGROUND.to_vec(),
            decimals: Some(1),
            ..Self::default()
        }
    }

    pub fn foreground(&self) -> Vec<Stop> {
        if self.stops.is_empty() {
            vec![Stop {
                at: self.low,
                colour: self.colour,
            }]
        } else {
            self.stops.clone()
        }
    }

    pub fn background(&self) -> Vec<Stop> {
        if !self.show_track {
            Vec::new()
        } else if self.track_stops.is_empty() {
            vec![Stop {
                at: self.low,
                colour: self.track,
            }]
        } else {
            self.track_stops.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct NumberLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    pub size: f32,
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub weight: u16,
    #[serde(skip_serializing_if = "Typeface::is_plain")]
    pub typeface: Typeface,
    pub colour: Colour,
    pub unit: bool,
    pub show_value: bool,
    pub align: Align,
    pub down: Align,
}

impl Default for NumberLook {
    fn default() -> Self {
        Self {
            decimals: None,
            size: 16.0,
            weight: 400,
            typeface: Typeface::default(),
            colour: Colour::WHITE,
            unit: true,
            show_value: true,
            align: Align::Start,
            down: Align::Centre,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct NameLook {
    pub size: f32,
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub weight: u16,
    #[serde(skip_serializing_if = "Typeface::is_plain")]
    pub typeface: Typeface,
    pub colour: Colour,
    pub across: Align,
    pub down: Align,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fallback: String,
}

impl Default for NameLook {
    fn default() -> Self {
        Self {
            size: 22.0,
            weight: 400,
            typeface: Typeface::default(),
            colour: Colour::WHITE,
            across: Align::Start,
            down: Align::Start,
            fallback: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Handle {
    #[default]
    Slider,
    Button,
    Switch,
    Field,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Look {
    Value(ValueLook),
    Ring(RingLook),
    Number(NumberLook),
    Name(NameLook),
    Fan {
        colour: Colour,
    },
    LogChart {
        chart: String,
        #[serde(default = "five_minutes")]
        refresh: u32,
        #[serde(default = "yes")]
        background: bool,
    },
    Drawing {
        node: Node,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<LayoutCode>,
    },
    Control {
        #[serde(default)]
        handle: Handle,
        #[serde(default)]
        to: f64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        control: String,
        #[serde(default)]
        face: ControlFace,
    },
}

fn five_minutes() -> u32 {
    300
}

pub const LOG_CHART_REFRESH: (u32, u32) = (120, 86_400);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ControlFace {
    pub show_icon: bool,
    pub icon_size: f32,
    pub show_name: bool,
    pub show_value: bool,
    pub size: f32,
    #[serde(default = "normal", skip_serializing_if = "is_normal")]
    pub weight: u16,
    #[serde(skip_serializing_if = "Typeface::is_plain")]
    pub typeface: Typeface,
    pub colour: Colour,
}

impl Default for ControlFace {
    fn default() -> Self {
        Self {
            show_icon: true,
            icon_size: 30.0,
            show_name: true,
            show_value: true,
            size: 14.0,
            weight: 400,
            typeface: Typeface::default(),
            colour: Colour::WHITE,
        }
    }
}

impl ValueLook {
    pub fn typeface(&self) -> Typeface {
        Typeface {
            family: self.family.clone(),
            italic: self.italic,
        }
    }

    pub fn statistics_font(&self) -> TextFont {
        TextFont {
            typeface: self
                .statistics_typeface
                .clone()
                .unwrap_or_else(|| self.typeface()),
            weight: self.statistics_weight.unwrap_or(self.weight),
            size: self.statistics_size,
        }
    }

    pub fn axis_font(&self) -> TextFont {
        TextFont {
            typeface: self
                .axis_typeface
                .clone()
                .unwrap_or_else(|| self.typeface()),
            weight: self.axis_weight.unwrap_or(self.weight),
            size: self.axis_size,
        }
    }
}

impl RingLook {
    fn own_font(&mut self, key: &str) -> Option<(&mut Typeface, &mut u16, &mut f32)> {
        match key {
            "value-font" => Some((
                &mut self.value_typeface,
                &mut self.value_weight,
                &mut self.value_size,
            )),
            "unit-font" => Some((
                &mut self.unit_typeface,
                &mut self.unit_weight,
                &mut self.unit_size,
            )),
            "title-font" => Some((
                &mut self.title_typeface,
                &mut self.title_weight,
                &mut self.title_size,
            )),
            "range-font" => Some((
                &mut self.range_typeface,
                &mut self.range_weight,
                &mut self.range_size,
            )),
            _ => None,
        }
    }

    pub fn font(&self, key: &str) -> TextFont {
        let mut look = self.clone();
        let (typeface, weight, size) = match look.own_font(key) {
            Some((typeface, weight, size)) => (std::mem::take(typeface), *weight, *size),
            None => (Typeface::default(), 400, 0.0),
        };
        TextFont {
            typeface,
            weight,
            size,
        }
    }
}

impl Look {
    fn own_font(&mut self, key: &str) -> Option<(&mut Typeface, &mut u16, &mut f32)> {
        match self {
            Self::Ring(look) => look.own_font(key),
            _ if key != "font" => None,
            Self::Number(look) => Some((&mut look.typeface, &mut look.weight, &mut look.size)),
            Self::Name(look) => Some((&mut look.typeface, &mut look.weight, &mut look.size)),
            Self::Control { face, .. } => {
                Some((&mut face.typeface, &mut face.weight, &mut face.size))
            }
            _ => None,
        }
    }

    pub fn font(&self, key: &str) -> Option<TextFont> {
        match (self, key) {
            (Self::Value(look), "font") => Some(TextFont {
                typeface: look.typeface(),
                weight: look.weight,
                size: look.size,
            }),
            (Self::Value(look), "statistics-font") => Some(look.statistics_font()),
            (Self::Value(look), "axis-font") => Some(look.axis_font()),
            _ => {
                let mut look = self.clone();
                let (typeface, weight, size) = look.own_font(key)?;
                Some(TextFont {
                    typeface: std::mem::take(typeface),
                    weight: *weight,
                    size: *size,
                })
            }
        }
    }

    pub fn set_font(&mut self, key: &str, font: TextFont) {
        match (&mut *self, key) {
            (Self::Value(look), "font") => {
                look.family = font.typeface.family;
                look.italic = font.typeface.italic;
                look.weight = font.weight;
                look.size = font.size;
            }
            (Self::Value(look), "statistics-font") => {
                look.statistics_typeface = Some(font.typeface);
                look.statistics_weight = Some(font.weight);
                look.statistics_size = font.size;
            }
            (Self::Value(look), "axis-font") => {
                look.axis_typeface = Some(font.typeface);
                look.axis_weight = Some(font.weight);
                look.axis_size = font.size;
            }
            _ => {
                if let Some((typeface, weight, size)) = self.own_font(key) {
                    *typeface = font.typeface;
                    *weight = font.weight;
                    *size = font.size;
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f32,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub snap: bool,
    #[serde(
        rename = "grid-size",
        default = "grid",
        skip_serializing_if = "is_grid"
    )]
    pub grid: f32,
    #[serde(rename = "device-units", default, skip_serializing_if = "is_default")]
    pub device_units: DeviceUnits,
    #[serde(flatten)]
    pub look: Look,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceUnits {
    #[default]
    None,
    Limits,
    All,
}

impl Look {
    fn convert(&mut self, value: impl Fn(f64) -> f64, factor: f64) {
        match self {
            Self::Value(look) => {
                (look.low, look.high) = (value(look.low), value(look.high));
                look.smallest *= factor;
                look.major *= factor as f32;
                look.minor *= factor as f32;
                for band in &mut look.bands {
                    band.to = value(f64::from(band.to)) as f32;
                }
                for stop in &mut look.stops {
                    stop.at = value(stop.at);
                }
            }
            Self::Ring(look) => {
                (look.low, look.high) = (value(look.low), value(look.high));
                look.fixed = look.fixed.map(&value);
                for stop in look.stops.iter_mut().chain(&mut look.track_stops) {
                    stop.at = value(stop.at);
                }
            }
            _ => {}
        }
    }
}

impl Element {
    pub fn new(place: (f32, f32, f32, f32), value: &str, look: Look) -> Self {
        Self {
            x: place.0,
            y: place.1,
            w: place.2,
            h: place.3,
            value: value.to_string(),
            opacity: 1.0,
            snap: true,
            grid: GRID,
            device_units: DeviceUnits::None,
            look,
        }
    }

    pub fn in_shown_units(&self, (factor, offset): (f64, f64)) -> Self {
        let mut shown = self.clone();
        shown.look.convert(|value| value * factor + offset, factor);
        shown
    }

    pub fn into_device_units(mut self, (factor, offset): (f64, f64)) -> Self {
        let exact = |value: f64| (value * 1e9).round() / 1e9;
        self.look
            .convert(|value| exact((value - offset) / factor), 1.0 / factor);
        self
    }

    pub fn with_plain_limits(mut self) -> Self {
        self.look
            .convert(|value| (value * 100.0).round() / 100.0, 1.0);
        self
    }

    pub fn with_shown_decimals(mut self, factor: f64) -> Self {
        if factor >= 1.0 || self.device_units != DeviceUnits::All {
            return self;
        }
        match &mut self.look {
            Look::Value(look) => look.decimals = None,
            Look::Ring(look) => look.decimals = None,
            Look::Drawing { node, .. } => {
                for child in &mut node.children {
                    if let Kind::Text(text) = &mut child.kind {
                        for part in &mut text.parts {
                            if let Part::Number { decimals } = part {
                                *decimals = None;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        self
    }

    pub fn snapped(&self, value: f32) -> f32 {
        if self.snap && self.grid > 0.0 {
            (value / self.grid).round() * self.grid
        } else {
            value.round()
        }
    }

    pub fn settle(&mut self) -> bool {
        self.settle_to(DEPTH)
    }

    fn settle_to(&mut self, depth: usize) -> bool {
        const FAR: f32 = 100_000.0;
        const BIG: f32 = 1000.0;
        self.x = within(self.x, -FAR, FAR, 0.0);
        self.y = within(self.y, -FAR, FAR, 0.0);
        self.w = within(self.w, 1.0, FAR, 100.0);
        self.h = within(self.h, 1.0, FAR, 100.0);
        self.opacity = within(self.opacity, 0.0, 1.0, 1.0);
        self.grid = within(self.grid, 1.0, MOST_GRID, GRID);
        match &mut self.look {
            Look::Value(look) => {
                let made = ValueLook::default();
                (look.low, look.high) = range(look.low, look.high);
                look.size = within(look.size, 1.0, BIG, made.size);
                look.statistics_size = within(look.statistics_size, 1.0, BIG, made.statistics_size);
                look.axis_size = within(look.axis_size, 1.0, BIG, made.axis_size);
                look.smallest = within64(look.smallest, f64::MIN_POSITIVE, 1e12, made.smallest);
                look.minutes = look.minutes.min(24 * 60);
                look.line_width = within(look.line_width, 0.0, BIG, made.line_width);
                look.thickness = within(look.thickness, 2.0, FAR, made.thickness);
                look.border_width = within(look.border_width, 0.0, BIG, made.border_width);
                look.band_width = within(look.band_width, 1.0, BIG, made.band_width);
                look.marker_width = within(look.marker_width, 1.0, BIG, made.marker_width);
                look.sweep = whole_degrees(f64::from(look.sweep), DIAL_SWEEP, made.sweep);
                look.major = within(look.major, 0.0, 1e12, made.major);
                look.minor = within(look.minor, 0.0, 1e12, made.minor);
                look.bands.retain(|band| band.to.is_finite());
                look.stops.retain(|stop| stop.at.is_finite());
            }
            Look::Ring(look) => {
                let made = RingLook::default();
                (look.low, look.high) = range(look.low, look.high);
                look.fixed = look
                    .fixed
                    .filter(|fixed| fixed.is_finite())
                    .map(|fixed| fixed.clamp(-1e12, 1e12));
                for stop in look.stops.iter_mut().chain(look.track_stops.iter_mut()) {
                    stop.at = within64(stop.at, -1e12, 1e12, look.low);
                }
                look.thickness = within(look.thickness, 1.0, FAR, made.thickness);
                look.start = within(look.start, -360.0, 360.0, made.start);
                look.speed = within(look.speed, 1.0, 10.0, made.speed);
                look.sweep = whole_degrees(f64::from(look.sweep), RING_SWEEP, made.sweep);
                look.value_size = within(look.value_size, 1.0, BIG, made.value_size);
                look.unit_size = within(look.unit_size, 1.0, BIG, made.unit_size);
                look.title_size = within(look.title_size, 1.0, BIG, made.title_size);
                look.range_size = within(look.range_size, 1.0, BIG, made.range_size);
                for offset in [
                    &mut look.value_offset,
                    &mut look.title_offset,
                    &mut look.range_offset,
                    &mut look.range_gap,
                    &mut look.unit_gap,
                ] {
                    *offset = within(*offset, -FAR, FAR, 0.0);
                }
            }
            Look::Number(look) => look.size = within(look.size, 1.0, BIG, 16.0),
            Look::Name(look) => look.size = within(look.size, 1.0, BIG, 22.0),
            Look::LogChart { refresh, .. } => {
                *refresh = (*refresh).clamp(LOG_CHART_REFRESH.0, LOG_CHART_REFRESH.1);
            }
            Look::Drawing { node, code } => {
                if code
                    .as_ref()
                    .is_some_and(|code| code.text.len() > MOST_CODE)
                {
                    *code = None;
                }
                if let Some(code) = code {
                    code.size = within(code.size, 1.0, 1000.0, LayoutCode::TEXT_SIZE);
                }
                return node.settle_to(depth);
            }
            Look::Control { to, face, .. } => {
                *to = within64(*to, -1e12, 1e12, 0.0);
                face.icon_size = within(face.icon_size, 1.0, BIG, 30.0);
                face.size = within(face.size, 1.0, BIG, 14.0);
            }
            Look::Fan { .. } => {}
        }
        false
    }

    pub fn upgrade_unversioned(&mut self) {
        match &mut self.look {
            Look::Ring(look) => look.stack_texts(self.w),
            Look::Value(look) if look.style == Style::Headline && self.h > 24.0 => {
                look.style = Style::Text;
                if (self.w, self.h, look.size) == (197.5, 67.5, 14.0) {
                    look.size = 20.0;
                }
            }
            _ => {}
        }
    }

    pub fn least(&self) -> (f32, f32) {
        match &self.look {
            Look::Value(look) => match look.style {
                Style::Headline => (60.0, 16.0),
                Style::Text => (40.0, 30.0),
                Style::Bar => (20.0, 20.0),
                Style::Chart => (80.0, 40.0),
                Style::Gauge => (80.0, 50.0),
            },
            Look::Ring(_) => (60.0, 60.0),
            Look::Number(_) => (20.0, 12.0),
            Look::Name(_) => (20.0, 12.0),
            Look::Fan { .. } => (320.0, 150.0),
            Look::LogChart { .. } => (160.0, 100.0),
            Look::Drawing { .. } => (5.0, 5.0),
            Look::Control { .. } => (40.0, 24.0),
        }
    }

    pub fn description(&self) -> &'static str {
        match &self.look {
            Look::Value(look) => look.style.name(),
            Look::Ring(_) => tr_static("Ring gauge"),
            Look::Number(_) => tr_static("Number"),
            // i18n: a kind of page element: the name of the value it is bound to
            Look::Name(_) => tr_static("Name"),
            Look::Fan { .. } => tr_static("Fan"),
            Look::LogChart { .. } => tr_static("Saved chart"),
            Look::Drawing { code: Some(_), .. } => tr_static("User defined"),
            Look::Drawing { node, .. } => match &node.kind {
                Kind::Text(_) => tr_static("Text"),
                Kind::Rectangle => tr_static("Rectangle"),
                Kind::Ellipse => tr_static("Circle"),
                Kind::Image { .. } => tr_static("Image"),
                Kind::Icon { .. } => tr_static("Icon"),
                // i18n: a kind of page element: an area of one colour
                _ if node.children.is_empty() => tr_static("Panel"),
                // i18n: a kind of page element: shapes and texts put together
                _ => tr_static("Drawing"),
            },
            // i18n: a kind of page element: something to set a value with
            Look::Control { .. } => tr_static("Control"),
        }
    }
}

pub const DIAL_SWEEP: (f32, f32) = (60.0, 180.0);
pub const RING_SWEEP: (f32, f32) = (50.0, 360.0);

pub fn whole_degrees(angle: f64, (low, high): (f32, f32), otherwise: f32) -> f32 {
    within(angle.round() as f32, low, high, otherwise)
}

pub fn within(value: f32, low: f32, high: f32, otherwise: f32) -> f32 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        otherwise
    }
}

fn within64(value: f64, low: f64, high: f64, otherwise: f64) -> f64 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        otherwise
    }
}

fn range(low: f64, high: f64) -> (f64, f64) {
    let low = within64(low, -1e12, 1e12, 0.0);
    let high = within64(high, -1e12, 1e12, low + 100.0);
    (low, if high > low { high } else { low + 1.0 })
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct OldWidget {
    kind: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    value: String,
    colour: u32,
}

impl OldWidget {
    fn upgraded(&self) -> Element {
        let colour = Colour::rgb(self.colour & 0x00FF_FFFF);
        let look = match self.kind.as_str() {
            "gauge" => Look::Ring(RingLook {
                colour,
                ..RingLook::default()
            }),
            "chart" => Look::Value(ValueLook {
                style: Style::Chart,
                background: Colour::rgb(0x1F_2428),
                line: colour,
                area: [colour.faded(0.2), colour.faded(0.6)],
                ..ValueLook::default()
            }),
            "fan" => Look::Fan { colour },
            _ => Look::Value(ValueLook {
                style: Style::Text,
                background: colour,
                ..ValueLook::default()
            }),
        };
        Element::new((self.x, self.y, self.w, self.h), &self.value, look)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageDef {
    pub name: String,
    #[serde(default)]
    pub elements: Vec<Element>,
    #[serde(default, skip_serializing_if = "is_no")]
    pub unlocked: bool,
    #[serde(
        rename = "grid-size",
        default = "grid",
        skip_serializing_if = "is_grid"
    )]
    pub grid: f32,
    #[serde(default, skip_serializing_if = "is_no")]
    pub autoload: bool,
    #[serde(default, skip_serializing)]
    widgets: Vec<OldWidget>,
}

impl Default for PageDef {
    fn default() -> Self {
        Self::new("", Vec::new())
    }
}

impl PageDef {
    pub fn new(name: &str, elements: Vec<Element>) -> Self {
        Self {
            name: name.to_string(),
            elements,
            unlocked: false,
            grid: GRID,
            autoload: false,
            widgets: Vec::new(),
        }
    }

    pub fn upgrade(&mut self) {
        let old = std::mem::take(&mut self.widgets);
        self.elements.extend(old.iter().map(OldWidget::upgraded));
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PagesFile {
    #[serde(default)]
    pub version: u32,
    pub pages: Vec<PageDef>,
    #[serde(
        default,
        rename = "quadro-starters",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub device_starters: BTreeSet<String>,
}

pub const MOST_GRID: f32 = 10_000.0;

impl PagesFile {
    pub const VERSION: u32 = 2;

    pub fn new(pages: Vec<PageDef>, device_starters: BTreeSet<String>) -> Self {
        Self {
            version: Self::VERSION,
            pages,
            device_starters,
        }
    }

    pub fn is_newer(text: &str) -> bool {
        #[derive(Deserialize)]
        struct Stamp {
            #[serde(default)]
            version: u32,
        }
        serde_json::from_str::<Stamp>(text).is_ok_and(|stamp| stamp.version > Self::VERSION)
    }

    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let mut file: Self = serde_json::from_str(text)?;
        let unversioned = file.version < 1;
        for page in &mut file.pages {
            page.upgrade();
            page.grid = within(page.grid, 1.0, MOST_GRID, GRID);
            if unversioned {
                page.elements
                    .iter_mut()
                    .for_each(Element::upgrade_unversioned);
            }
            for element in &mut page.elements {
                element.settle_to(usize::MAX);
            }
        }
        file.version = Self::VERSION;
        Ok(file)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exchange {
    pub format: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub elements: Vec<Element>,
}

impl Exchange {
    pub const FORMAT: &'static str = "coldplate-page";
}

pub const CARD: Colour = Colour::rgb(0x16_202B);
pub const TILE: Colour = Colour::rgb(0x1F_2D3B);
pub const BAR_BORDER: Colour = Colour::rgb(0x8A_97A4);
pub const SERIES: [Colour; 8] = [
    Colour::rgb(0x3E_C9B4),
    Colour::rgb(0xF0_A93B),
    Colour::rgb(0xE0_6C5A),
    Colour::rgb(0x7F_B86A),
    Colour::rgb(0x9B_8AE6),
    Colour::rgb(0x5A_A7E0),
    Colour::rgb(0xD9_8BC0),
    Colour::rgb(0xC9_BF8A),
];

fn number_with_unit(decimals: Option<u8>) -> Vec<Part> {
    vec![
        Part::Number { decimals },
        Part::Words(vec![" ".to_string()]),
        Part::Unit,
    ]
}

pub fn value_tile(colour: Colour, name_size: f32, decimals: Option<u8>) -> Node {
    let mut name = Node::text(vec![Part::Name], name_size)
        .at(Align::Stretch, Align::Start)
        .with_margin(10.0, 5.0, 5.0, 0.0);
    if let Kind::Text(text) = &mut name.kind {
        text.wrap = true;
    }
    Node::panel(colour).with_children(vec![
        name,
        Node::text(number_with_unit(decimals), 24.0).at(Align::Centre, Align::Centre),
    ])
}

pub fn profile_tile() -> Node {
    let rule = |profile: f64, colour: u32| {
        (
            Condition {
                test: Compare::GreaterOrEqual,
                than: profile,
            },
            Colour::rgb(colour),
        )
    };
    let mut number =
        Node::text(vec![Part::Number { decimals: Some(0) }], 32.0).at(Align::Centre, Align::Centre);
    if let Kind::Text(text) = &mut number.kind {
        text.bold = true;
    }
    Node::panel(TILE).with_children(vec![
        Node {
            kind: Kind::Rectangle,
            fill: Some(Paint::ByValue {
                otherwise: Colour::TRANSPARENT,
                rules: coldplate_ipc::GlobalProfile::COLOURS
                    .iter()
                    .zip(1u8..)
                    .map(|(colour, profile)| rule(f64::from(profile), *colour))
                    .collect(),
            }),
            ..Node::default()
        },
        Node::text(vec![Part::Name], 14.0)
            .at(Align::Stretch, Align::Start)
            .with_margin(10.0, 10.0, 0.0, 0.0),
        number,
    ])
}

pub fn alarm_tile() -> Node {
    let state = |level: f64, icon: &str, colour: Colour, motion: Motion| {
        let mut node = Node::icon(icon, colour);
        node.show = Some(Condition {
            test: Compare::Equal,
            than: level,
        });
        node.motion = motion;
        node
    };
    Node {
        kind: Kind::Grid {
            rows: vec![Track::Auto, Track::Share(1.0)],
            columns: Vec::new(),
        },
        fill: Some(Paint::Solid(TILE)),
        children: vec![
            Node::text(vec![Part::Words(vec![tr("Alarm state")])], 14.0)
                .with_margin(10.0, 5.0, 0.0, 0.0),
            Node {
                row: 1,
                margin: [5.0; 4],
                children: vec![
                    state(0.0, "check-circle", Colour::WHITE, Motion::Still)
                        .with_margin(10.0, 10.0, 10.0, 10.0),
                    state(1.0, "warning", SERIES[1], Motion::Still),
                    state(2.0, "warning", SERIES[2], Motion::Blink),
                ],
                ..Node::default()
            },
        ],
        ..Node::default()
    }
}

fn history_tile(x: f32, value: &str, colour: Colour) -> Element {
    Element::new(
        (x, 10.0, 390.0, 185.0),
        value,
        Look::Value(ValueLook {
            style: Style::Chart,
            size: 18.0,
            range: ChartRange::Auto,
            line: colour,
            area: [colour.faded(0.08), colour.faded(0.45)],
            x_labels: true,
            ..ValueLook::default()
        }),
    )
}

fn starter_values<'a>(
    prefix: &'a str,
    keys: &'a [&'a str],
    right: f32,
    top: f32,
    height: f32,
    size: f32,
) -> impl Iterator<Item = Element> + 'a {
    let step = (right / keys.len().max(1) as f32 / GRID).floor() * GRID;
    keys.iter().enumerate().map(move |(i, key)| {
        let left = 10.0 + i as f32 * step;
        let width = if i + 1 == keys.len() {
            right - left
        } else {
            step - 10.0
        };
        Element::new(
            (left, top, width, height),
            &format!("{prefix}{key}"),
            Look::Value(ValueLook {
                size,
                decimals: matches!(*key, "quality2" | "power1").then_some(2),
                ..ValueLook::default()
            }),
        )
    })
}

pub fn starter_pump(prefix: &str, second_chart: &str, keys: &[&str]) -> Vec<Element> {
    let mut elements = vec![
        history_tile(10.0, &format!("{prefix}coolant"), SERIES[5]),
        history_tile(410.0, &format!("{prefix}{second_chart}"), SERIES[0]),
    ];
    for (x, channel, colour) in [(10.0, "pump", SERIES[5]), (410.0, "fan", SERIES[0])] {
        elements.push(Element::new(
            (x, 205.0, 390.0, 185.0),
            &format!("{prefix}{channel}/speed"),
            Look::Fan { colour },
        ));
    }
    elements.extend(starter_values(prefix, keys, 800.0, 400.0, 95.0, 26.0));
    elements
}

fn farbwerk_temperatures(prefix: &str, height: f32) -> impl Iterator<Item = Element> {
    [SERIES[0], SERIES[1], SERIES[4], SERIES[5]]
        .into_iter()
        .enumerate()
        .map(move |(i, colour)| {
            let x = 10.0 + (i % 2) as f32 * 310.0;
            Element {
                y: 10.0 + (i / 2) as f32 * (height + 10.0),
                w: 300.0,
                h: height,
                ..history_tile(x, &format!("{prefix}temp{}", i + 1), colour)
            }
        })
}

pub fn starter_farbwerk360(prefix: &str, linux: bool) -> Vec<Element> {
    let mut elements: Vec<_> = farbwerk_temperatures(prefix, 185.0).collect();
    if !linux {
        elements.extend(starter_values(
            prefix,
            &["firmware"],
            620.0,
            400.0,
            85.0,
            24.0,
        ));
    }
    elements
}

pub fn starter_farbwerk_usb(prefix: &str) -> Vec<Element> {
    let mut tiles = Vec::with_capacity(17);
    tiles.extend(farbwerk_temperatures(prefix, 105.0));
    for output in 1..=4 {
        let y = 240.0 + (output - 1) as f32 * 76.0;
        for (i, channel) in ["red", "green", "blue"].into_iter().enumerate() {
            tiles.push(Element::new(
                (10.0 + i as f32 * 207.0, y, 196.0, 66.0),
                &format!("{prefix}output{output}/{channel}"),
                Look::Value(ValueLook {
                    style: Style::Bar,
                    size: 16.0,
                    thickness: 10.0,
                    line: [SERIES[2], SERIES[3], SERIES[5]][i],
                    grow: false,
                    ..ValueLook::default()
                }),
            ));
        }
    }
    tiles.push(Element::new(
        (10.0, 544.0, 610.0, 60.0),
        &format!("{prefix}firmware"),
        Look::Value(ValueLook::default()),
    ));
    tiles
}

pub fn starter_flow_meter(prefix: &str, linux: bool) -> Vec<Element> {
    let [flow, left_temp, right_temp] = if linux {
        ["flow1", "temp1", "temp2"]
    } else {
        ["flow", "external", "internal"]
    };
    let mut elements = vec![
        Element {
            w: 610.0,
            ..history_tile(10.0, &format!("{prefix}{flow}"), SERIES[0])
        },
        Element {
            y: 205.0,
            w: 300.0,
            ..history_tile(10.0, &format!("{prefix}{left_temp}"), SERIES[5])
        },
        Element {
            y: 205.0,
            w: 300.0,
            ..history_tile(320.0, &format!("{prefix}{right_temp}"), SERIES[1])
        },
    ];
    if !linux {
        elements.push(Element::new(
            (10.0, 400.0, 610.0, 85.0),
            &format!("{prefix}firmware"),
            Look::Value(ValueLook {
                size: 24.0,
                ..ValueLook::default()
            }),
        ));
    }
    elements
}

pub fn starter_high_flow_next(prefix: &str, keys: &[&str]) -> Vec<Element> {
    let mut elements = starter_flow_meter(prefix, true);
    elements.extend(starter_values(prefix, keys, 620.0, 400.0, 85.0, 24.0));
    elements
}

pub fn starter_high_flow_next_usb(prefix: &str) -> Vec<Element> {
    let mut elements = Vec::with_capacity(10);
    for (i, (key, colour)) in [("flow", 0), ("flow2", 4), ("internal", 5), ("external", 1)]
        .into_iter()
        .enumerate()
    {
        let x = 10.0 + (i % 2) as f32 * 400.0;
        elements.push(Element {
            y: 10.0 + (i / 2) as f32 * 165.0,
            h: 155.0,
            ..history_tile(x, &format!("{prefix}{key}"), SERIES[colour])
        });
    }
    for (top, keys) in [
        (340.0, ["quality", "conductivity", "power"]),
        (435.0, ["supply", "usb-supply", "firmware"]),
    ] {
        elements.extend(starter_values(prefix, &keys, 800.0, top, 85.0, 24.0));
    }
    elements
}

pub fn starter_poweradjust3(prefix: &str) -> Vec<Element> {
    let mut elements = vec![
        history_tile(10.0, &format!("{prefix}external"), SERIES[5]),
        history_tile(410.0, &format!("{prefix}flow"), SERIES[0]),
        Element::new(
            (10.0, 205.0, 390.0, 185.0),
            &format!("{prefix}fan/speed"),
            Look::Fan { colour: SERIES[5] },
        ),
    ];
    for (key, top) in [("controller", 205.0), ("firmware", 302.5)] {
        elements.push(Element::new(
            (410.0, top, 390.0, 87.5),
            &format!("{prefix}{key}"),
            Look::Value(ValueLook {
                size: 24.0,
                ..ValueLook::default()
            }),
        ));
    }
    elements
}

pub fn starter_leakshield(prefix: &str) -> Vec<Element> {
    let mut elements = vec![
        history_tile(10.0, &format!("{prefix}pressure"), SERIES[5]),
        history_tile(410.0, &format!("{prefix}level"), SERIES[0]),
    ];
    for (row, keys) in [
        &["minimum", "target", "maximum"][..],
        &["filled", "capacity", "volume-change"],
        &["pressure-change", "rpm", "flow"],
        &["pump-time"],
    ]
    .into_iter()
    .enumerate()
    {
        elements.extend(starter_values(
            prefix,
            keys,
            800.0,
            205.0 + row as f32 * 95.0,
            85.0,
            24.0,
        ));
    }
    elements
}

pub fn starter_ampinel(prefix: &str) -> Vec<Element> {
    let mut elements = vec![
        history_tile(10.0, &format!("{prefix}power"), SERIES[1]),
        history_tile(410.0, &format!("{prefix}hotspot"), SERIES[2]),
    ];
    for (row, keys) in [
        &["current", "voltage"][..],
        &["channel1", "channel2", "channel3"],
        &["channel4", "channel5", "channel6"],
    ]
    .into_iter()
    .enumerate()
    {
        elements.extend(starter_values(
            prefix,
            keys,
            800.0,
            205.0 + row as f32 * 95.0,
            85.0,
            24.0,
        ));
    }
    elements
}

pub const AQUAERO_ROWS: [&[&str]; 5] = [
    &["fan1/speed", "fan2/speed", "fan3/speed", "fan4/speed"],
    &["fan1/output", "fan2/output", "fan3/output", "fan4/output"],
    &["flow1", "flow2"],
    &["temp1", "temp2", "temp3", "temp4"],
    &["temp5", "temp6", "temp7", "temp8"],
];

pub fn starter_aquaero(prefix: &str) -> Vec<Element> {
    let mut elements = Vec::with_capacity(18);
    for (row, keys) in AQUAERO_ROWS.into_iter().enumerate() {
        let top = 10.0 + row as f32 * 95.0;
        elements.extend(starter_values(prefix, keys, 600.0, top, 85.0, 22.0));
    }
    elements
}

pub fn starter_aquaero4(prefix: &str, temperatures: &[String]) -> Vec<Element> {
    let temperatures: Vec<_> = temperatures.iter().map(String::as_str).collect();
    let [fans, _, _, _, _] = AQUAERO_ROWS;
    let mut elements = Vec::new();
    for (row, keys) in [fans, &["flow"]]
        .into_iter()
        .chain(temperatures.chunks(3))
        .enumerate()
    {
        let top = 10.0 + row as f32 * 95.0;
        elements.extend(starter_values(prefix, keys, 600.0, top, 85.0, 22.0));
    }
    elements
}

pub fn starter_quadro(prefix: &str) -> Vec<Element> {
    let mut elements = Vec::new();
    let mut tile = |place, key: &str, look: ValueLook| {
        elements.push(Element::new(
            place,
            &format!("{prefix}{key}"),
            Look::Value(look),
        ));
    };
    let colours = [SERIES[0], SERIES[5], SERIES[1], SERIES[2]];
    for input in quadro::TemperatureSensor::all() {
        tile(
            (10.0 + input.index() as f32 * 200.0, 10.0, 190.0, 85.0),
            &format!("temp{}", input.number()),
            ValueLook {
                colour: colours[input.index()],
                size: 28.0,
                ..ValueLook::default()
            },
        );
    }
    let flow = SERIES[0];
    tile(
        (10.0, 105.0, 390.0, 135.0),
        "flow1",
        ValueLook {
            style: Style::Chart,
            size: 16.0,
            range: ChartRange::Auto,
            line: flow,
            area: [flow.faded(0.08), flow.faded(0.45)],
            x_labels: true,
            ..ValueLook::default()
        },
    );
    for (left, key) in [(410.0, "supply"), (610.0, "profile")] {
        tile(
            (left, 105.0, 190.0, 135.0),
            key,
            ValueLook {
                size: 30.0,
                ..ValueLook::default()
            },
        );
    }
    for fan in quadro::Fan::all() {
        let x = 10.0 + 400.0 * (fan.index() % 2) as f32;
        let y = 250.0 + 175.0 * (fan.index() / 2) as f32;
        elements.push(Element::new(
            (x, y, 390.0, 165.0),
            &format!("{prefix}fan{}/speed", fan.number()),
            Look::Fan {
                colour: colours[fan.index()],
            },
        ));
    }
    elements
}

fn octo_heading(value_at_end: bool, decimals: u8) -> Node {
    const VALUE_AT: f32 = 140.0;
    let mut value = Node::text(number_with_unit(Some(decimals)), 18.0)
        .at(
            if value_at_end {
                Align::End
            } else {
                Align::Start
            },
            Align::Start,
        )
        .with_margin(0.0, 4.0, 10.0, 0.0);
    value.column = 1;
    let name = vec![Part::Name, Part::Words(vec!["  ".into()])];
    let mut children = vec![Node::text(name, 18.0).with_margin(10.0, 4.0, 0.0, 0.0)];
    if !value_at_end {
        children.push(Node {
            width: Some(VALUE_AT),
            ..Node::default()
        });
    }
    children.push(value);
    Node {
        kind: Kind::Grid {
            rows: Vec::new(),
            columns: vec![Track::Auto, Track::Share(1.0)],
        },
        fill: Some(Paint::Solid(CARD)),
        children,
        ..Node::default()
    }
}

fn octo_large_tile(colour: Colour) -> Node {
    let mut name = Node::text(vec![Part::Name], 14.0).with_margin(10.0, 5.0, 5.0, 0.0);
    if let Kind::Text(text) = &mut name.kind {
        text.wrap = true;
    }
    let mut value = Node::text(number_with_unit(Some(1)), 24.0)
        .at(Align::End, Align::Start)
        .with_margin(0.0, 5.0, 10.0, 0.0);
    value.column = 1;
    Node {
        kind: Kind::Grid {
            rows: Vec::new(),
            columns: vec![Track::Share(1.0), Track::Auto],
        },
        fill: Some(Paint::Solid(colour)),
        children: vec![name, value],
        ..Node::default()
    }
}

fn octo_dial_words(decimals: u8) -> Node {
    let line = |parts, size, top| {
        Node::text(parts, size)
            .at(Align::Centre, Align::Start)
            .with_margin(0.0, top, 0.0, 0.0)
    };
    Node {
        children: vec![
            line(number_with_unit(Some(decimals)), 14.0, 54.0),
            line(vec![Part::Name], 10.0, 80.0),
        ],
        ..Node::default()
    }
}

fn octo_ring(colour: Colour) -> RingLook {
    RingLook {
        low: 10.0,
        high: 50.0,
        decimals: Some(1),
        colour,
        track: Colour::rgb(0x55_616E),
        blend: Blend::Single,
        cap: Cap::Flat,
        thickness: 15.0,
        value_colour: colour,
        value_offset: -8.0,
        unit_colour: colour,
        title_colour: colour,
        title_offset: 20.0,
        range_colour: colour,
        range_offset: 51.0,
        range_gap: 50.0,
        ..RingLook::default()
    }
}

fn octo_chart(colour: Colour, (low, high): (f64, f64)) -> ValueLook {
    ValueLook {
        style: Style::Chart,
        show_title: false,
        low,
        high,
        line: colour,
        line_width: 3.0,
        area: [colour.faded(0.2), colour.faded(0.45)],
        ..ValueLook::default()
    }
}

pub fn starter_octo(left: f32, top: f32) -> Vec<Element> {
    const TEMPERATURE: (f64, f64) = (10.0, 50.0);
    const FLOW: (f64, f64) = (0.0, 200.0);
    let [water, second, flow] = [SERIES[5], SERIES[7], SERIES[1]];
    let mut elements = Vec::new();
    let mut add = |place: (f32, f32, f32, f32), value: &str, look: Look| {
        let mut element = Element::new(
            (left + place.0, top + place.1, place.2, place.3),
            value,
            look,
        );
        if matches!(value, "octo/sensor1" | "octo/sensor2" | "octo/flow") {
            element.device_units = DeviceUnits::All;
        }
        elements.push(element);
    };
    let drawing = |node| Look::Drawing { node, code: None };

    let flow_ring = RingLook {
        low: FLOW.0,
        high: FLOW.1,
        decimals: Some(0),
        track: Colour::rgb(0x5C_5140),
        cap: Cap::Round,
        thickness: 20.0,
        sweep: 180.0,
        value_size: 40.0,
        value_offset: -21.0,
        title_offset: 17.0,
        show_range: false,
        ..octo_ring(flow)
    };
    for (y, value, ring) in [
        (10.0, "octo/sensor1", octo_ring(water)),
        (230.0, "octo/sensor2", octo_ring(second)),
        (450.0, "octo/flow", flow_ring),
    ] {
        add((10.0, y, 210.0, 210.0), "", drawing(Node::panel(CARD)));
        add((20.0, y + 10.0, 190.0, 190.0), value, Look::Ring(ring));
    }

    let dial = |low, high, major, bands: &[(f32, Colour)]| {
        Look::Value(ValueLook {
            style: Style::Gauge,
            show_title: false,
            background: Colour::TRANSPARENT,
            low,
            high,
            major,
            minor: major / 2.0,
            bands: bands
                .iter()
                .map(|&(to, colour)| Band { to, colour })
                .collect(),
            band_width: 10.0,
            marker: false,
            ..ValueLook::default()
        })
    };
    let (good, bad) = (SERIES[3], SERIES[2]);
    let power = dial(0.0, 100.0, 20.0, &[(80.0, SERIES[0]), (100.0, bad)]);
    let supply = dial(7.0, 15.0, 2.0, &[(9.9, bad), (13.0, good), (15.0, bad)]);
    for (y, value, decimals, look) in [
        (670.0, "octo/total-power", 0, power),
        (780.0, "octo/supply", 1, supply),
    ] {
        let place = (10.0, y, 210.0, 100.0);
        add(place, "", drawing(Node::panel(CARD)));
        add(place, value, look);
        add(place, value, drawing(octo_dial_words(decimals)));
    }

    let water_chart = ValueLook {
        x_labels: true,
        staggered: true,
        ..octo_chart(water, TEMPERATURE)
    };
    for (y, w, value, look) in [
        (10.0, 430.0, "octo/sensor1", water_chart),
        (
            230.0,
            430.0,
            "octo/sensor2",
            octo_chart(second, TEMPERATURE),
        ),
        (450.0, 210.0, "octo/flow", octo_chart(flow, FLOW)),
    ] {
        let heading = octo_heading(w < 300.0, 0);
        add((230.0, y, w, 210.0), value, drawing(heading));
        add((230.0, y + 30.0, w - 5.0, 180.0), value, Look::Value(look));
    }

    let ink = Colour::WHITE;
    let curve = ValueLook {
        background: Colour::TRANSPARENT,
        range: ChartRange::AtLeast,
        line_width: 2.0,
        area: [ink.faded(0.1), ink.faded(0.35)],
        x_axis: false,
        y_axis: false,
        grid: Colour::TRANSPARENT,
        ..octo_chart(ink.faded(0.8), (0.0, 100.0))
    };
    for (x, y, value, colour) in [
        (450.0, 450.0, "octo/sensor3", 0x00_77AD),
        (450.0, 560.0, "octo/sensor4", 0x0F_5F39),
        (230.0, 670.0, "octo/soft1", 0xA8_5C00),
        (230.0, 780.0, "octo/soft2", 0x8E_2530),
    ] {
        let tile = octo_large_tile(Colour::rgb(colour));
        add((x, y, 210.0, 100.0), value, drawing(tile));
        let look = Look::Value(curve.clone());
        add((x, y + 35.0, 210.0, 65.0), value, look);
    }
    for (x, y, value, colour) in [
        (450.0, 670.0, "octo/soft3", 0x5B_3A8E),
        (560.0, 670.0, "octo/soft4", 0x7A_6A1E),
        (450.0, 780.0, "octo/soft5", 0x46_6F9E),
        (560.0, 780.0, "octo/soft6", 0x8E_2530),
    ] {
        let tile = value_tile(Colour::rgb(colour), 11.0, Some(1));
        add((x, y, 100.0, 100.0), value, drawing(tile));
    }

    let rows = [water, SERIES[3], flow, SERIES[6]];
    for fan in 0..8u8 {
        let (column, row) = (f32::from(fan % 2), f32::from(fan / 2));
        add(
            (670.0 + 440.0 * column, 10.0 + 220.0 * row, 430.0, 210.0),
            &format!("octo/fan{}/speed", fan + 1),
            Look::Fan {
                colour: rows[usize::from(fan / 2)],
            },
        );
    }
    for (y, value, tile) in [
        (10.0, "octo/profile", profile_tile()),
        (120.0, "octo/alarm", alarm_tile()),
    ] {
        add((1550.0, y, 100.0, 100.0), value, drawing(tile));
    }
    elements
}
