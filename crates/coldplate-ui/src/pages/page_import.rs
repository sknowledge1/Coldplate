use std::collections::HashMap;

use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::{InputValue, VirtualSensor};
use roxmltree::{Document, Node as Xml};

use super::drawing::{Align, leave_out_pictures};
use super::model::{
    Band, ChartRange, ControlFace, DIAL_SWEEP, Element, Handle, LOG_CHART_REFRESH, LayoutCode,
    Look, MOST_CODE, NameLook, NumberLook, PageDef, RING_SWEEP, RingLook, StatisticsPlace, Style,
    Typeface, ValueLook, ring_place, value_tile, whole_degrees,
};
use super::palette::Colour;
use super::ring::{Blend, Cap, Stop};
use super::xaml::{self, Defaults};

#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub page: PageDef,
    pub unbound: usize,
    pub approximate: usize,
    pub skipped: usize,
    pub pictures: Vec<String>,
    pub controls_to_choose: usize,
    pub charts_to_choose: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Known<'a> {
    pub inputs: &'a [InputValue],
    pub sensors: &'a [VirtualSensor],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Automation {
    Input,
    Virtual,
}

impl Known<'_> {
    pub(super) fn value(&self, kind: Automation, names: &[String]) -> Option<String> {
        let all: Vec<(&str, String)> = match kind {
            Automation::Input => self
                .inputs
                .iter()
                .map(|input| (input.name.as_str(), format!("host/{}", input.host_id())))
                .collect(),
            Automation::Virtual => self
                .sensors
                .iter()
                .map(|sensor| (sensor.name.as_str(), format!("host/{}", sensor.host_id())))
                .collect(),
        };
        names.iter().find_map(|name| {
            let name = name.trim();
            all.iter()
                .find(|(known, _)| known.trim() == name)
                .or_else(|| {
                    all.iter()
                        .find(|(known, _)| known.trim().eq_ignore_ascii_case(name))
                })
                .map(|(_, id)| id.clone())
        })
    }

    fn input(&self, value: &str) -> Option<&InputValue> {
        let id = value.strip_prefix("host/input/")?;
        self.inputs.iter().find(|input| input.id == id)
    }

    pub(super) fn input_by_id(&self, id: &str) -> Option<String> {
        let wanted = id_key(id);
        self.inputs
            .iter()
            .find(|input| !wanted.is_empty() && id_key(&input.id) == wanted)
            .map(|input| format!("host/{}", input.host_id()))
    }

    pub(super) fn own(&self, value: &str, names: &[String]) -> Option<String> {
        let kind = if value.starts_with("host/input/") {
            Automation::Input
        } else if value.starts_with("host/virtual/") {
            Automation::Virtual
        } else {
            return Some(value.to_string());
        };
        let here = self
            .inputs
            .iter()
            .map(|input| input.host_id())
            .chain(self.sensors.iter().map(|sensor| sensor.host_id()))
            .any(|id| value.strip_prefix("host/") == Some(id.as_str()));
        if here {
            Some(value.to_string())
        } else {
            self.value(kind, names)
        }
    }
}

pub(super) fn id_key(id: &str) -> String {
    id.chars()
        .filter(|c| *c != '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

pub(super) fn automation_value(connection: &str) -> Option<(Automation, String)> {
    let rest = connection.strip_prefix("service_data:")?;
    let (_, path) = rest.split_once(':')?;
    let path = path.strip_suffix("\\Name").unwrap_or(path);
    let (folder, id) = path.rsplit_once('/')?;
    let kind = match folder {
        "data\\sensor\\inputs" => Automation::Input,
        "data\\sensor\\virtualsensors" => Automation::Virtual,
        _ => return None,
    };
    Some((kind, id_key(id)))
}

fn names_given(items: Xml) -> HashMap<(Automation, String), Vec<String>> {
    let mut ranked: HashMap<(Automation, String), Vec<(u8, String)>> = HashMap::new();
    for item in items.children().filter(Xml::is_element) {
        let Some(key) = text(item, "connection").and_then(automation_value) else {
            continue;
        };
        let from_source = text(item, "TitleSource") == Some("datasource")
            || flag(item, "TitleNameFromSource") == Some(true);
        let given = [
            (0, text(item, "FallbackName")),
            (if from_source { 1 } else { 2 }, text(item, "Title")),
        ];
        for (rank, name) in given {
            if let Some(name) = name.filter(|name| !name.is_empty()) {
                ranked
                    .entry(key.clone())
                    .or_default()
                    .push((rank, name.to_string()));
            }
        }
    }
    ranked
        .into_iter()
        .map(|(key, mut names)| {
            names.sort_by_key(|(rank, _)| *rank);
            let mut sorted: Vec<String> = Vec::new();
            for (_, name) in names {
                if !sorted.contains(&name) {
                    sorted.push(name);
                }
            }
            (key, sorted)
        })
        .collect()
}

impl Imported {
    pub fn remarks(&self) -> Option<String> {
        let mut remarks = Vec::new();
        if self.unbound > 0 {
            remarks.push(trn(
                "{n} element is bound to values this computer does not have; pick another value \
                 in their settings",
                "{n} elements are bound to values this computer does not have; pick another \
                 value in their settings",
                self.unbound,
                &[],
            ));
        }
        if self.approximate > 0 {
            remarks.push(left_out(self.approximate));
        }
        if self.skipped > 0 {
            remarks.push(trn(
                "{n} element is of a kind Coldplate does not know and left out",
                "{n} elements are of a kind Coldplate does not know and left out",
                self.skipped,
                &[],
            ));
        }
        if self.controls_to_choose > 0 {
            remarks.push(trn(
                "{n} control has to be given one of its input value's controls in its settings",
                "{n} controls have to be given one of their input value's controls in their \
                 settings",
                self.controls_to_choose,
                &[],
            ));
        }
        if self.charts_to_choose > 0 {
            remarks.push(trn(
                "{n} saved chart element has no chart yet; choose one in its settings",
                "{n} saved chart elements have no chart yet; choose one in their settings",
                self.charts_to_choose,
                &[],
            ));
        }
        if !self.pictures.is_empty() {
            remarks.push(trn(
                "{n} picture in XAML code is not shown",
                "{n} pictures in XAML code are not shown",
                self.pictures.len(),
                &[],
            ));
        }
        notice(&remarks)
    }
}

fn left_out(count: usize) -> String {
    trn(
        "{n} element uses effects that Coldplate leaves out",
        "{n} elements use effects that Coldplate leaves out",
        count,
        &[],
    )
}

fn notice(remarks: &[String]) -> Option<String> {
    // i18n: after a page file was read; {0} is what there is to say about it,
    // i18n: one or more remarks with "; " between them
    (!remarks.is_empty()).then(|| trf("Imported. {0}.", &[&remarks.join("; ")]))
}

pub fn exchange_remarks(cut: usize) -> Option<String> {
    if cut == 0 {
        return None;
    }
    notice(&[left_out(cut)])
}

pub(super) fn child<'a>(node: Xml<'a, 'a>, name: &str) -> Option<Xml<'a, 'a>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

pub(super) fn text<'a>(node: Xml<'a, 'a>, name: &str) -> Option<&'a str> {
    child(node, name)
        .and_then(|child| child.text())
        .map(str::trim)
}

fn number(node: Xml, name: &str) -> Option<f64> {
    text(node, name)?
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
}

fn flag(node: Xml, name: &str) -> Option<bool> {
    match text(node, name)? {
        "true" | "True" => Some(true),
        "false" | "False" => Some(false),
        _ => None,
    }
}

fn colour(node: Xml, name: &str) -> Option<Colour> {
    let holder = child(node, name)?;
    let written = text(holder, "c").or_else(|| holder.text().map(str::trim))?;
    Colour::parse(written)
}

fn channels(node: Xml) -> Option<Colour> {
    let channel = |name: &str| number(node, name).map(|value| value.clamp(0.0, 255.0) as u32);
    Some(Colour(
        channel("A")? << 24 | channel("R")? << 16 | channel("G")? << 8 | channel("B")?,
    ))
}

struct Font {
    size: f32,
    colour: Colour,
}

fn font(node: Xml, name: &str) -> Option<Font> {
    let font = child(node, name)?;
    Some(Font {
        size: number(font, "size")? as f32,
        colour: text(font, "col").and_then(Colour::parse)?,
    })
}

fn font_typeface(node: Xml, name: &str) -> Typeface {
    let font = child(node, name);
    let family = font
        .and_then(|font| text(font, "f"))
        .filter(|family| !family.eq_ignore_ascii_case("Segoe UI"))
        .unwrap_or("")
        .to_string();
    let style = font.and_then(|font| text(font, "st"));
    Typeface {
        family,
        italic: style.is_some_and(|style| {
            style.eq_ignore_ascii_case("Italic") || style.eq_ignore_ascii_case("Oblique")
        }),
    }
}

fn font_weight(node: Xml, name: &str) -> u16 {
    let named = child(node, name).and_then(|font| text(font, "w"));
    match named.map(str::to_ascii_lowercase).as_deref() {
        Some("thin") => 100,
        Some("extralight" | "ultralight") => 200,
        Some("light") => 300,
        Some("medium") => 500,
        Some("semibold" | "demibold") => 600,
        Some("bold") => 700,
        Some("extrabold" | "ultrabold") => 800,
        Some("black" | "heavy" | "extrablack" | "ultrablack") => 900,
        _ => 400,
    }
}

pub fn value_id(connection: &str) -> Option<String> {
    let (device, rest) = connection.split_once(':')?;
    let (_, path) = rest.split_once(':')?;
    if device == "coldplate" {
        let id = path.strip_suffix("\\Name").unwrap_or(path);
        return (!id.is_empty()).then(|| id.to_string());
    }
    let path = path.strip_prefix("data\\").unwrap_or(path);
    let path = path.strip_suffix("\\Name").unwrap_or(path);
    let parts: Vec<&str> = path.split('\\').collect();
    let counted = |text: &str, limit: usize| {
        text.parse::<usize>()
            .ok()
            .filter(|index| *index < limit)
            .map(|index| index + 1)
    };
    if device != "octo" {
        return None;
    }
    match parts[..] {
        ["temperatures", index] => Some(format!("octo/sensor{}", counted(index, 4)?)),
        ["sensors", index] => Some(format!("octo/soft{}", counted(index, 16)?)),
        ["flow"] => Some("octo/flow".to_string()),
        ["power"] => Some("octo/total-power".to_string()),
        ["vcc"] => Some("octo/supply".to_string()),
        ["current"] => Some("octo/total-current".to_string()),
        ["currentProfile"] => Some("octo/profile".to_string()),
        ["alarm", "alarmLevel"] => Some("octo/alarm".to_string()),
        ["fans", index, key] => {
            let key = match key {
                "speed" => "speed",
                "power" => "output",
                "voltage" => "voltage",
                "current" => "current",
                "performance" => "power",
                _ => return None,
            };
            Some(format!("octo/fan{}/{key}", counted(index, 8)?))
        }
        _ => None,
    }
}

fn value_look(item: Xml) -> ValueLook {
    let defaults = ValueLook::default();
    let style = match text(item, "ItemStyle").unwrap_or("") {
        "CHART" => Style::Chart,
        "BARGRAPH" => Style::Bar,
        "GAUGE" => Style::Gauge,
        "ONLY_TITLE" | "HEADLINE" | "HEADER" | "TITLE" => Style::Headline,
        _ => Style::Text,
    };
    let font = font(item, "font");
    let statistics_font = self::font(item, "fontStatistic");
    let axis_font = self::font(item, "ChartAxisFont");
    let gauge = child(item, "gauge");
    let mut bands = Vec::new();
    for colours in item
        .children()
        .filter(|entry| entry.is_element() && entry.tag_name().name() == "colors")
    {
        let mut pending = None;
        for entry in colours.children().filter(Xml::is_element) {
            match entry.tag_name().name() {
                "col" => pending = text(entry, "c").and_then(Colour::parse),
                "position" => {
                    let to = entry
                        .text()
                        .and_then(|text| text.trim().parse::<f32>().ok());
                    if let (Some(colour), Some(to)) = (pending.take(), to) {
                        bands.push(Band { to, colour });
                    }
                }
                _ => {}
            }
        }
    }
    let line = colour(item, "chartLineColor").unwrap_or(defaults.line);
    let axis = colour(item, "ChartAxisColor").unwrap_or(defaults.axis);
    let background_shown = number(item, "backgroundOpacity").unwrap_or(0.0) > 0.0
        || text(item, "backgroundMode") == Some("User");
    let (low, high) = match (style, gauge) {
        (Style::Gauge, Some(gauge)) => (
            number(gauge, "Minimum").unwrap_or(0.0),
            number(gauge, "Maximum").unwrap_or(100.0),
        ),
        (Style::Bar, _) => (
            number(item, "BarStartValue").unwrap_or(0.0),
            number(item, "BarEndValue").unwrap_or(100.0),
        ),
        _ => (
            number(item, "rangeMin").unwrap_or(0.0),
            number(item, "rangeMax").unwrap_or(100.0),
        ),
    };
    let first = bands
        .first()
        .map_or(Colour::rgb(0x00_00FF), |band| band.colour);
    let area = if style == Style::Chart {
        [first, first]
    } else {
        defaults.area
    };
    let bar_colour = first;
    let blends = matches!(style, Style::Chart | Style::Bar);
    let stops = if blends && bands.len() > 1 {
        bands
            .iter()
            .map(|band| Stop {
                at: f64::from(band.to),
                colour: band.colour,
            })
            .collect()
    } else {
        Vec::new()
    };
    let typeface = font_typeface(item, "font");
    ValueLook {
        style,
        title: (text(item, "TitleSource") != Some("datasource"))
            .then(|| text(item, "Title").unwrap_or("").to_string()),
        show_title: flag(item, "TitleShow").unwrap_or(true),
        decimals: number(item, "numberPrecision").map(|decimals| decimals.clamp(0.0, 6.0) as u8),
        size: font.as_ref().map_or(defaults.size, |font| font.size),
        colour: font.as_ref().map_or(defaults.colour, |font| font.colour),
        family: typeface.family,
        italic: typeface.italic,
        weight: font_weight(item, "font"),
        background: if background_shown {
            colour(item, "backgroundColor")
                .unwrap_or(defaults.background)
                .faded(number(item, "backgroundOpacity").map_or(1.0, |opacity| {
                    if opacity > 0.0 { opacity as f32 } else { 1.0 }
                }))
        } else {
            Colour::TRANSPARENT
        },
        statistics: flag(item, "showStatistic").unwrap_or(false),
        statistics_place: match text(item, "statisticPosition") {
            Some("bottom") => StatisticsPlace::Bottom,
            _ => StatisticsPlace::Right,
        },
        statistics_size: statistics_font
            .as_ref()
            .map_or(defaults.statistics_size, |font| font.size),
        statistics_weight: statistics_font
            .is_some()
            .then_some(font_weight(item, "fontStatistic")),
        statistics_typeface: statistics_font
            .is_some()
            .then(|| font_typeface(item, "fontStatistic")),
        statistics_colour: statistics_font.as_ref().map(|font| font.colour),
        low,
        high: if high > low { high } else { low + 1.0 },
        grow: flag(item, "chartGrowRangeValue").unwrap_or(false),
        range: match text(item, "chartRangeSettings") {
            Some("manually") => ChartRange::Manual,
            Some("auto") => ChartRange::Auto,
            _ => ChartRange::AtLeast,
        },
        smallest: number(item, "zoomMax")
            .filter(|reach| *reach > 0.0)
            .unwrap_or(defaults.smallest),
        minutes: number(item, "logTimespan")
            .filter(|minutes| *minutes >= 0.0)
            .map_or(defaults.minutes, |minutes| minutes.min(60.0) as u16),
        line: if style == Style::Bar {
            bar_colour
        } else {
            line
        },
        line_width: number(item, "chartLineWidth").map_or(defaults.line_width, |w| w as f32),
        area,
        area_blend: false,
        x_axis: flag(item, "ChartShowXAxis").unwrap_or(true),
        y_axis: flag(item, "ChartShowYAxis").unwrap_or(true),
        x_labels: flag(item, "ChartShowXAxisLabels").unwrap_or(false),
        staggered: true,
        y_labels: flag(item, "ChartShowYAxisLabels").unwrap_or(true),
        axis,
        axis_size: axis_font
            .as_ref()
            .map_or(defaults.axis_size, |font| font.size),
        axis_weight: axis_font
            .is_some()
            .then_some(font_weight(item, "ChartAxisFont")),
        axis_typeface: axis_font
            .is_some()
            .then(|| font_typeface(item, "ChartAxisFont")),
        axis_text: Some(axis),
        grid: colour(item, "ChartValueGridColor").unwrap_or(defaults.grid),
        upright: text(item, "BarOrientation") == Some("Vertical"),
        steps: flag(item, "ShowBarGrid").unwrap_or(false),
        bar_value: flag(item, "showBarValue").unwrap_or(true),
        thickness: number(item, "barHeight").map_or(defaults.thickness, |size| size as f32),
        border: colour(item, "BarBorderColor").unwrap_or(defaults.border),
        border_width: number(item, "BarBorderWidth")
            .map_or(defaults.border_width, |width| width as f32),
        bar_back: colour(item, "BarBackgroundBorderColor").unwrap_or(defaults.bar_back),
        bands: if style == Style::Gauge {
            bands
        } else {
            Vec::new()
        },
        stops,
        band_width: gauge
            .and_then(|gauge| number(gauge, "IndicatorHeight"))
            .map_or(defaults.band_width, |width| width as f32),
        marker: gauge
            .and_then(|gauge| flag(gauge, "ShowStatisticBar"))
            .unwrap_or(defaults.marker),
        marker_colour: gauge
            .and_then(|gauge| colour(gauge, "StatisticColor"))
            .unwrap_or(defaults.marker_colour),
        marker_width: gauge
            .and_then(|gauge| number(gauge, "StatisticHeight"))
            .map_or(defaults.marker_width, |width| width as f32),
        needle: gauge
            .and_then(|gauge| colour(gauge, "NeedleColor"))
            .unwrap_or(defaults.needle),
        sweep: gauge
            .and_then(|gauge| number(gauge, "ScaleAngle"))
            .map_or(defaults.sweep, |angle| {
                whole_degrees(angle, DIAL_SWEEP, defaults.sweep)
            }),
        major: gauge
            .and_then(|gauge| number(gauge, "MajorTickStep"))
            .map_or(defaults.major, |step| step as f32),
        minor: gauge
            .and_then(|gauge| number(gauge, "MinorTickStep"))
            .map_or(defaults.minor, |step| step as f32),
    }
}

fn ring_offset(item: Xml, name: &str, otherwise: f32) -> f32 {
    number(item, name).map_or(otherwise, |offset| ring_place(offset as f32))
}

fn ring_stops(item: Xml, name: &str) -> Vec<Stop> {
    item.children()
        .filter(|entry| entry.is_element() && entry.tag_name().name() == name)
        .filter_map(|entry| {
            Some(Stop {
                at: number(entry, "Value")?,
                colour: channels(child(entry, "Color")?)?,
            })
        })
        .collect()
}

fn ring_look(item: Xml) -> RingLook {
    let defaults = RingLook::default();
    let title_font = font(item, "TitleFont");
    let value_font = font(item, "ValueFont");
    let unit_font = font(item, "UnitFont");
    let range_font = font(item, "MinMaxFont");
    let blend = if flag(item, "GaugeSingleColorMode") == Some(true) {
        Blend::Single
    } else if flag(item, "ShowGradientColors") == Some(false) {
        Blend::Steps
    } else {
        Blend::Gradient
    };
    let cap = match text(item, "GaugeLineCap") {
        Some("Flat") => Cap::Flat,
        Some("Triangle") => Cap::Triangle,
        _ => Cap::Round,
    };
    let unit_text = text(item, "UnitText").unwrap_or("");
    RingLook {
        title: (flag(item, "TitleNameFromSource") == Some(false))
            .then(|| text(item, "Title").unwrap_or("").to_string()),
        show_title: flag(item, "ShowTitle").unwrap_or(true),
        decimals: number(item, "numberPrecision").map(|decimals| decimals.clamp(0.0, 6.0) as u8),
        low: number(item, "Minimum").unwrap_or(defaults.low),
        high: number(item, "Maximum").unwrap_or(defaults.high),
        fixed: if flag(item, "OverrideValue") == Some(true) {
            number(item, "CurrentValue")
        } else {
            None
        },
        stops: ring_stops(item, "ForegroundItems"),
        track_stops: ring_stops(item, "BackgroundItems"),
        show_track: flag(item, "ShowBackground").unwrap_or(true),
        blend,
        cap,
        thickness: number(item, "GaugeThickness").map_or(defaults.thickness, |t| t as f32),
        start: number(item, "GaugeRotation").map_or(defaults.start, |angle| angle as f32),
        sweep: number(item, "GaugeTotalAngle").map_or(defaults.sweep, |angle| {
            whole_degrees(angle, RING_SWEEP, defaults.sweep)
        }),
        animate: flag(item, "UseAnimation").unwrap_or(true),
        show_value: flag(item, "ShowValue").unwrap_or(true),
        value_size: value_font
            .as_ref()
            .map_or(defaults.value_size, |font| font.size),
        value_weight: font_weight(item, "ValueFont"),
        value_typeface: font_typeface(item, "ValueFont"),
        value_colour: value_font
            .as_ref()
            .map_or(defaults.value_colour, |font| font.colour),
        value_offset: ring_offset(item, "ValueOffset", defaults.value_offset),
        show_unit: flag(item, "ShowUnit").unwrap_or(true),
        unit: (flag(item, "UnitFromSource") == Some(false)).then(|| unit_text.to_string()),
        unit_size: unit_font
            .as_ref()
            .map_or(defaults.unit_size, |font| font.size),
        unit_weight: font_weight(item, "UnitFont"),
        unit_typeface: font_typeface(item, "UnitFont"),
        unit_colour: unit_font
            .as_ref()
            .map_or(defaults.unit_colour, |font| font.colour),
        unit_below: number(item, "UnitOrientationInt") == Some(1.0),
        unit_gap: number(item, "UnitOffset").map_or(defaults.unit_gap, |gap| gap as f32),
        title_size: title_font
            .as_ref()
            .map_or(defaults.title_size, |font| font.size),
        title_weight: font_weight(item, "TitleFont"),
        title_typeface: font_typeface(item, "TitleFont"),
        title_colour: title_font
            .as_ref()
            .map_or(defaults.title_colour, |font| font.colour),
        title_offset: ring_offset(item, "TitleOffset", defaults.title_offset),
        show_range: flag(item, "ShowMinMax").unwrap_or(true),
        range_size: range_font
            .as_ref()
            .map_or(defaults.range_size, |font| font.size),
        range_weight: font_weight(item, "MinMaxFont"),
        range_typeface: font_typeface(item, "MinMaxFont"),
        range_colour: range_font
            .as_ref()
            .map_or(defaults.range_colour, |font| font.colour),
        range_offset: ring_offset(item, "MinMaxOffset", defaults.range_offset),
        range_gap: number(item, "MinMaxDistance").map_or(defaults.range_gap, |gap| gap as f32),
        ..defaults
    }
}

fn number_look(item: Xml) -> NumberLook {
    let defaults = NumberLook::default();
    let font = font(item, "font");
    let aligned = text(item, "text_aligment").unwrap_or("");
    NumberLook {
        decimals: number(item, "numberPrecision").map(|decimals| decimals.clamp(0.0, 6.0) as u8),
        size: font.as_ref().map_or(defaults.size, |font| font.size),
        weight: font_weight(item, "font"),
        typeface: font_typeface(item, "font"),
        colour: font.as_ref().map_or(defaults.colour, |font| font.colour),
        unit: flag(item, "showUnit").unwrap_or(true),
        show_value: flag(item, "showValue").unwrap_or(true),
        align: if aligned.ends_with("Right") {
            Align::End
        } else if aligned.ends_with("Center") {
            Align::Centre
        } else {
            Align::Start
        },
        down: if aligned.starts_with("Top") {
            Align::Start
        } else if aligned.starts_with("Bottom") {
            Align::End
        } else {
            Align::Centre
        },
    }
}

fn nine_places(text: &str) -> (Align, Align) {
    let part = |word: &str| match word {
        "Top" | "Left" => Align::Start,
        "Center" => Align::Centre,
        "Bottom" | "Right" => Align::End,
        _ => Align::Start,
    };
    let split = text
        .char_indices()
        .skip(1)
        .find(|(_, c)| c.is_ascii_uppercase())
        .map_or(text.len(), |(at, _)| at);
    (part(&text[split..]), part(&text[..split]))
}

fn name_look(item: Xml) -> NameLook {
    let defaults = NameLook::default();
    let font = font(item, "font");
    let (across, down) = nine_places(text(item, "text_aligment").unwrap_or(""));
    NameLook {
        size: font.as_ref().map_or(defaults.size, |font| font.size),
        weight: font_weight(item, "font"),
        typeface: font_typeface(item, "font"),
        colour: font.as_ref().map_or(defaults.colour, |font| font.colour),
        across,
        down,
        fallback: text(item, "FallbackName").unwrap_or("").to_string(),
    }
}

pub fn import(file: &str, known: Known) -> Result<Imported, String> {
    let document = Document::parse(file.trim_start_matches('\u{feff}'))
        .map_err(|error| trf("The file is not a page file: {0}", &[&error]))?;
    let root = document.root_element();
    let Some(items) = child(root, "Items").filter(|_| root.tag_name().name() == "SettingsGroup")
    else {
        return Err(tr("The file is not a page file."));
    };
    let mut imported = Imported {
        page: PageDef::new(
            text(root, "Name").unwrap_or(&tr("Imported page")),
            Vec::new(),
        ),
        unbound: 0,
        approximate: 0,
        skipped: 0,
        pictures: Vec::new(),
        controls_to_choose: 0,
        charts_to_choose: 0,
    };
    let names = names_given(items);
    let automation = |kind: Automation, id: &str| {
        names
            .get(&(kind, id_key(id)))
            .and_then(|names| known.value(kind, names))
    };
    if let Some(grid) = number(root, "GridSize").filter(|grid| *grid >= 1.0) {
        imported.page.grid = grid.min(f64::from(super::model::MOST_GRID)) as f32;
    }

    let mut placed: Vec<(f64, usize, Element)> = Vec::new();
    for (order, item) in items.children().filter(Xml::is_element).enumerate() {
        let kind = item
            .attributes()
            .find(|attribute| attribute.name() == "type")
            .map_or("", |attribute| attribute.value());
        let place = (
            number(item, "X").unwrap_or(0.0) as f32,
            number(item, "Y").unwrap_or(0.0) as f32,
            number(item, "Width").unwrap_or(100.0).max(1.0) as f32,
            number(item, "Height").unwrap_or(100.0).max(1.0) as f32,
        );
        let z_order = number(item, "ZOrder").unwrap_or(0.0);
        let own_names: Vec<String> = text(item, "FallbackName")
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .into_iter()
            .collect();
        if let Some(mut own) = text(item, super::page_file::OWN_ENTRY)
            .and_then(|own| serde_json::from_str::<Element>(own).ok())
        {
            imported.approximate += usize::from(own.settle());
            if !own.value.is_empty() {
                match known.own(&own.value, &own_names) {
                    Some(value) => own.value = value,
                    None => imported.unbound += 1,
                }
            }
            placed.push((z_order, order, own));
            continue;
        }
        let connection = text(item, "connection").unwrap_or("");
        let mut bound = connection.contains(':');
        let mut value = value_id(connection)
            .and_then(|value| known.own(&value, &own_names))
            .or_else(|| {
                let (kind, id) = automation_value(connection)?;
                automation(kind, &id)
            });
        let look = match kind {
            "SettingsDataItem" => Look::Value(value_look(item)),
            "SettingsGauge" => Look::Ring(ring_look(item)),
            "SettingsSingleValue" => Look::Number(number_look(item)),
            "SettingsName" => Look::Name(name_look(item)),
            "SettingsLogData" => {
                imported.charts_to_choose += 1;
                Look::LogChart {
                    chart: String::new(),
                    refresh: number(item, "logTimespan")
                        .filter(|seconds| seconds.is_finite())
                        .map_or(300, |seconds| {
                            let (shortest, longest) = LOG_CHART_REFRESH;
                            seconds.clamp(f64::from(shortest), f64::from(longest)) as u32
                        }),
                    background: flag(item, "showBackground").unwrap_or(true),
                }
            }
            "SettingsInputControl" => {
                bound = true;
                let id = text(item, "InputId").unwrap_or("");
                value = automation(Automation::Input, id)
                    .or_else(|| known.value(Automation::Input, &own_names))
                    .or_else(|| known.input_by_id(id));
                let wanted = text(item, "ControllerId").map(id_key).unwrap_or_default();
                let controls = value
                    .as_deref()
                    .and_then(|value| known.input(value))
                    .map_or(&[][..], |input| &input.controls[..]);
                let control = controls
                    .iter()
                    .find(|control| id_key(&control.id) == wanted)
                    .or(match controls {
                        [only] => Some(only),
                        _ => None,
                    });
                if value.is_some() && control.is_none() {
                    imported.controls_to_choose += 1;
                }
                let defaults = ControlFace::default();
                let font = font(item, "font");
                Look::Control {
                    handle: Handle::Slider,
                    to: 0.0,
                    label: String::new(),
                    control: control
                        .map(|control| control.id.clone())
                        .unwrap_or_default(),
                    face: ControlFace {
                        show_icon: flag(item, "ShowIcon").unwrap_or(defaults.show_icon),
                        icon_size: number(item, "IconSize")
                            .filter(|size| *size > 0.0)
                            .map_or(defaults.icon_size, |size| size as f32),
                        show_name: flag(item, "ShowName").unwrap_or(defaults.show_name),
                        show_value: flag(item, "ShowValue").unwrap_or(defaults.show_value),
                        size: font.as_ref().map_or(defaults.size, |font| font.size),
                        weight: font_weight(item, "font"),
                        typeface: font_typeface(item, "font"),
                        colour: font.as_ref().map_or(defaults.colour, |font| font.colour),
                    },
                }
            }
            "SettingsXamlItem" => {
                let defaults = Defaults {
                    size: LayoutCode::TEXT_SIZE,
                    colour: Colour::WHITE,
                };
                let code = child(item, "xamlCode")
                    .and_then(|child| child.text())
                    .unwrap_or("");
                match xaml::translate(code.trim(), defaults) {
                    Ok(mut read) if xaml::draws_something(&read.node) => {
                        leave_out_pictures(&mut read.node, &[]);
                        imported.approximate += usize::from(read.approximate);
                        imported.pictures.extend(read.pictures);
                        Look::Drawing {
                            node: read.node,
                            code: (code.len() <= MOST_CODE).then(|| LayoutCode {
                                text: code.to_string(),
                                size: defaults.size,
                                colour: defaults.colour,
                            }),
                        }
                    }
                    _ if bound => {
                        imported.approximate += 1;
                        Look::Drawing {
                            node: value_tile(Colour::rgb(0x13_222D), 12.0, None),
                            code: None,
                        }
                    }
                    _ => {
                        imported.skipped += 1;
                        continue;
                    }
                }
            }
            _ => {
                imported.skipped += 1;
                continue;
            }
        };
        if bound && value.is_none() {
            imported.unbound += 1;
        }
        let mut element = Element::new(place, value.as_deref().unwrap_or(""), look);
        element.opacity =
            number(item, "Opacity").map_or(1.0, |opacity| opacity.clamp(0.0, 1.0) as f32);
        element.snap = flag(item, "SnapToGrid").unwrap_or(true);
        if let Some(grid) = number(item, "GridSize").filter(|grid| *grid >= 1.0) {
            element.grid = grid.min(f64::from(super::model::MOST_GRID)) as f32;
        }
        element.settle();
        placed.push((z_order, order, element));
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    imported.page.elements = placed.into_iter().map(|(_, _, element)| element).collect();
    if imported.page.elements.is_empty() && imported.skipped > 0 {
        return Err(tr(
            "The page file has nothing on it that Coldplate can show.",
        ));
    }
    Ok(imported)
}
