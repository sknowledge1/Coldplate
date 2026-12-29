use std::fmt::Write as _;

use super::drawing::{Align, Kind, Paint, Part};
use super::model::{
    ChartRange, ControlFace, Element, Look, NameLook, NumberLook, PageDef, RingLook,
    StatisticsPlace, Style, ValueLook,
};
use super::palette::Colour;
use super::ring::{Blend, Cap, Stop};

pub const OWN_ENTRY: &str = "ColdplateElement";

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

fn argb(colour: Colour) -> String {
    format!("#{:08x}", colour.0)
}

fn num(value: impl Into<f64>) -> String {
    let value: f64 = value.into();
    let rounded = (value * 1000.0).round() / 1000.0;
    format!("{rounded}")
}

pub fn connection(value: &str) -> String {
    let octo = |path: String| format!("octo:0:data\\{path}");
    let numbered = |rest: &str, prefix: &str| {
        rest.strip_prefix(prefix)?
            .parse::<usize>()
            .ok()
            .filter(|number| *number >= 1)
            .map(|number| number - 1)
    };
    if let Some(rest) = value.strip_prefix("octo/") {
        let path = match rest {
            "flow" => Some("flow".to_string()),
            "total-power" => Some("power".to_string()),
            "supply" => Some("vcc".to_string()),
            "total-current" => Some("current".to_string()),
            "profile" => Some("currentProfile".to_string()),
            "alarm" => Some("alarm\\alarmLevel".to_string()),
            _ => {
                if let Some(index) = numbered(rest, "sensor") {
                    Some(format!("temperatures\\{index}"))
                } else if let Some(index) = numbered(rest, "soft") {
                    Some(format!("sensors\\{index}"))
                } else if let Some((fan, key)) = rest.split_once('/') {
                    let key = match key {
                        "speed" => Some("speed"),
                        "output" => Some("power"),
                        "voltage" => Some("voltage"),
                        "current" => Some("current"),
                        "power" => Some("performance"),
                        _ => None,
                    };
                    numbered(fan, "fan")
                        .zip(key)
                        .map(|(index, key)| format!("fans\\{index}\\{key}"))
                } else {
                    None
                }
            }
        };
        if let Some(path) = path {
            return octo(path);
        }
    }
    format!("coldplate:0:{value}")
}

pub(super) struct Writer {
    pub(super) out: String,
    pub(super) depth: usize,
}

impl Writer {
    pub(super) fn line(&mut self, text: &str) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        self.out.push_str(text);
        self.out.push_str("\r\n");
    }

    pub(super) fn open(&mut self, tag: &str) {
        self.line(&format!("<{tag}>"));
        self.depth += 1;
    }

    pub(super) fn close(&mut self, tag: &str) {
        self.depth -= 1;
        self.line(&format!("</{tag}>"));
    }

    pub(super) fn value(&mut self, tag: &str, value: &str) {
        if value.is_empty() {
            self.line(&format!("<{tag} />"));
        } else {
            self.line(&format!("<{tag}>{}</{tag}>", escaped(value)));
        }
    }

    pub(super) fn flag(&mut self, tag: &str, on: bool) {
        self.value(tag, if on { "true" } else { "false" });
    }

    fn colour(&mut self, tag: &str, colour: Colour) {
        self.open(tag);
        self.value("c", &argb(colour));
        self.close(tag);
    }

    fn channels(&mut self, tag: &str, colour: Colour, at: f64) {
        self.open(tag);
        self.open("Color");
        for (name, channel) in [
            ("A", colour.alpha()),
            ("R", colour.red()),
            ("G", colour.green()),
            ("B", colour.blue()),
        ] {
            self.value(name, &channel.to_string());
        }
        self.close("Color");
        self.value("Value", &num(at));
        self.close(tag);
    }

    fn stops(&mut self, tag: &str, stops: &[Stop], alone: Colour) {
        if stops.is_empty() {
            self.channels(tag, alone, 0.0);
        }
        for stop in stops {
            self.channels(tag, stop.colour, stop.at);
        }
    }

    fn font(&mut self, tag: &str, size: f32, colour: Colour, weight: u16) {
        self.styled_font(tag, &Font::plain(size, colour, weight));
    }

    fn styled_font(&mut self, tag: &str, font: &Font) {
        self.open(tag);
        self.value("size", &num(font.size));
        self.value("w", weight_name(font.weight));
        self.value("st", "Normal");
        self.value(
            "f",
            if font.family.is_empty() {
                "Segoe UI"
            } else {
                font.family
            },
        );
        self.value("col", &argb(font.colour));
        self.close(tag);
    }
}

struct Font<'a> {
    size: f32,
    colour: Colour,
    family: &'a str,
    weight: u16,
}

impl Font<'_> {
    fn plain(size: f32, colour: Colour, weight: u16) -> Self {
        Self {
            size,
            colour,
            family: "",
            weight,
        }
    }
}

fn weight_name(weight: u16) -> &'static str {
    match weight {
        0..=150 => "Thin",
        151..=250 => "ExtraLight",
        251..=350 => "Light",
        351..=450 => "Normal",
        451..=550 => "Medium",
        551..=650 => "SemiBold",
        651..=750 => "Bold",
        751..=850 => "ExtraBold",
        _ => "Black",
    }
}

fn nine_places(across: Align, down: Align) -> String {
    let down = match down {
        Align::Stretch | Align::Start => "Top",
        Align::Centre => "Center",
        Align::End => "Bottom",
    };
    let across = match across {
        Align::Stretch | Align::Start => "Left",
        Align::Centre => "Center",
        Align::End => "Right",
    };
    format!("{down}{across}")
}

fn ring_offset(offset: f32) -> String {
    num((offset - 12.0) * 2.0)
}

fn item_kind(element: &Element) -> (&'static str, &'static str, Font<'_>) {
    match &element.look {
        Look::Value(look) => (
            "SettingsDataItem",
            "SensorData",
            Font {
                size: look.size,
                colour: look.colour,
                family: &look.family,
                weight: look.weight,
            },
        ),
        Look::Ring(look) => (
            "SettingsGauge",
            "Gauge",
            Font::plain(look.value_size, look.value_colour, look.value_weight),
        ),
        Look::Number(look) => (
            "SettingsSingleValue",
            "SingleValue",
            Font::plain(look.size, look.colour, look.weight),
        ),
        Look::Name(look) => (
            "SettingsName",
            "Name",
            Font::plain(look.size, look.colour, look.weight),
        ),
        Look::LogChart { .. } => (
            "SettingsLogData",
            "LogData",
            Font::plain(22.0, Colour::WHITE, 400),
        ),
        Look::Control { face, .. } => (
            "SettingsInputControl",
            "InputControl",
            Font::plain(face.size, face.colour, face.weight),
        ),
        Look::Fan { .. } | Look::Drawing { .. } => (
            "SettingsXamlItem",
            "XamlControl",
            Font::plain(22.0, Colour::WHITE, 400),
        ),
    }
}

fn value_item(w: &mut Writer, look: &ValueLook) {
    let style = match look.style {
        Style::Headline => "ONLY_TITLE",
        Style::Text => "MAIN_VALUE",
        Style::Bar => "BARGRAPH",
        Style::Chart => "CHART",
        Style::Gauge => "GAUGE",
    };
    w.value("ItemStyle", style);
    w.value(
        "TitleSource",
        if look.title.is_some() {
            "manual"
        } else {
            "datasource"
        },
    );
    w.value("Title", look.title.as_deref().unwrap_or(""));
    w.flag("TitleShow", look.show_title);
    let opacity = f32::from(look.background.alpha()) / 255.0;
    w.value("backgroundOpacity", &num(opacity));
    w.value("logTimespan", &look.minutes.to_string());
    if let Some(decimals) = look.decimals {
        w.value("numberPrecision", &decimals.to_string());
    }
    w.flag("showStatistic", look.statistics);
    w.value(
        "statisticPosition",
        match look.statistics_place {
            StatisticsPlace::Right => "right",
            StatisticsPlace::Bottom => "bottom",
        },
    );
    w.font(
        "fontStatistic",
        look.statistics_size,
        look.statistics_colour.unwrap_or(look.colour),
        look.statistics_weight.unwrap_or(look.weight),
    );
    w.value(
        "BarOrientation",
        if look.upright {
            "Vertical"
        } else {
            "Horizontal"
        },
    );
    w.value("barHeight", &num(look.thickness));
    w.flag("showBarValue", look.bar_value);
    w.flag("ShowBarGrid", look.steps);
    w.value("BarStartValue", &num(look.low));
    w.value("BarEndValue", &num(look.high));
    w.colour("BarBorderColor", look.border);
    w.value("BarBorderWidth", &num(look.border_width));
    w.colour("BarBackgroundBorderColor", look.bar_back);
    w.value(
        "chartRangeSettings",
        match look.range {
            ChartRange::Manual => "manually",
            ChartRange::Auto => "auto",
            ChartRange::AtLeast => "autoMinimumRange",
        },
    );
    w.value("rangeMin", &num(look.low));
    w.value("rangeMax", &num(look.high));
    w.value("zoomMax", &num(look.smallest));
    w.flag("chartGrowRangeValue", look.grow);
    w.value("chartLineWidth", &num(look.line_width));
    w.colour("chartLineColor", look.line);
    let colours: Vec<(Colour, f32)> = match look.style {
        Style::Chart | Style::Bar if !look.stops.is_empty() => look
            .stops
            .iter()
            .map(|stop| (stop.colour, stop.at as f32))
            .collect(),
        Style::Chart => vec![(look.area[0], 0.0), (look.area[1], 100.0)],
        Style::Bar => vec![(look.line, look.low as f32)],
        Style::Gauge => look
            .bands
            .iter()
            .map(|band| (band.colour, band.to))
            .collect(),
        Style::Headline | Style::Text => Vec::new(),
    };
    if colours.is_empty() {
        w.line("<colors />");
    } else {
        w.open("colors");
        for (colour, position) in colours {
            w.colour("col", colour);
            w.value("position", &num(position));
        }
        w.close("colors");
    }
    w.value(
        "backgroundMode",
        if look.background.alpha() > 0 {
            "User"
        } else {
            "Default"
        },
    );
    w.colour("backgroundColor", Colour(look.background.0 | 0xFF00_0000));
    w.open("gauge");
    w.value("IndicatorHeight", &num(look.band_width));
    w.colour("ScaleColor", look.line);
    w.value("Minimum", &num(look.low));
    w.value("Maximum", &num(look.high));
    w.colour("NeedleColor", look.needle);
    w.flag("ShowStatisticBar", look.marker);
    w.colour("StatisticColor", look.marker_colour);
    w.value("StatisticHeight", &num(look.marker_width));
    w.value("ScaleAngle", &num(look.sweep));
    w.value("MajorTickStep", &num(look.major));
    w.value("MinorTickStep", &num(look.minor));
    w.close("gauge");
    w.font(
        "ChartAxisFont",
        look.axis_size,
        look.axis_text.unwrap_or(look.axis),
        look.axis_weight.unwrap_or(look.weight),
    );
    w.colour("ChartAxisColor", look.axis);
    w.flag("ChartShowXAxis", look.x_axis);
    w.flag("ChartShowXAxisLabels", look.x_labels);
    w.flag("ChartShowYAxis", look.y_axis);
    w.flag("ChartShowYAxisLabels", look.y_labels);
    w.colour("ChartValueGridColor", look.grid);
}

fn ring_item(w: &mut Writer, look: &RingLook) {
    if let Some(decimals) = look.decimals {
        w.value("numberPrecision", &decimals.to_string());
    }
    w.value("Minimum", &num(look.low));
    w.value("Maximum", &num(look.high));
    w.flag("OverrideValue", look.fixed.is_some());
    w.value("CurrentValue", &num(look.fixed.unwrap_or(0.0)));
    w.flag("ShowTitle", look.show_title);
    w.font(
        "TitleFont",
        look.title_size,
        look.title_colour,
        look.title_weight,
    );
    w.value("Title", look.title.as_deref().unwrap_or(""));
    w.flag("TitleNameFromSource", look.title.is_none());
    w.value("TitleOffset", &ring_offset(look.title_offset));
    w.flag("ShowValue", look.show_value);
    w.font(
        "ValueFont",
        look.value_size,
        look.value_colour,
        look.value_weight,
    );
    w.value("ValueOffset", &ring_offset(look.value_offset));
    w.flag("ShowUnit", look.show_unit);
    w.font(
        "UnitFont",
        look.unit_size,
        look.unit_colour,
        look.unit_weight,
    );
    w.value("UnitText", look.unit.as_deref().unwrap_or(""));
    w.flag("UnitFromSource", look.unit.is_none());
    w.value(
        "UnitOrientationInt",
        if look.unit_below { "1" } else { "0" },
    );
    w.value("UnitOffset", &num(look.unit_gap));
    w.flag("ShowMinMax", look.show_range);
    w.font(
        "MinMaxFont",
        look.range_size,
        look.range_colour,
        look.range_weight,
    );
    w.value("MinMaxOffset", &ring_offset(look.range_offset));
    w.value("MinMaxDistance", &num(look.range_gap));
    w.flag("GaugeSingleColorMode", look.blend == Blend::Single);
    w.flag("ShowGradientColors", look.blend != Blend::Steps);
    w.value("GaugeThickness", &num(look.thickness));
    w.value("GaugeRotation", &num(look.start));
    w.value("GaugeTotalAngle", &num(look.sweep));
    w.value(
        "GaugeLineCap",
        match look.cap {
            Cap::Round => "Round",
            Cap::Flat => "Flat",
            Cap::Triangle => "Triangle",
        },
    );
    w.flag("ShowBackground", look.show_track);
    w.stops("BackgroundItems", &look.track_stops, look.track);
    w.stops("ForegroundItems", &look.stops, look.colour);
    w.flag("UseAnimation", look.animate);
}

fn number_item(w: &mut Writer, look: &NumberLook) {
    if let Some(decimals) = look.decimals {
        w.value("numberPrecision", &decimals.to_string());
    }
    w.flag("showValue", look.show_value);
    w.flag("showUnit", look.unit);
    w.value("text_aligment", &nine_places(look.align, look.down));
}

fn name_item(w: &mut Writer, look: &NameLook, name: Option<&str>) {
    w.value("FallbackName", name.unwrap_or(&look.fallback));
    w.value("text_aligment", &nine_places(look.across, look.down));
}

fn control_item(w: &mut Writer, face: &ControlFace) {
    w.flag("ShowIcon", face.show_icon);
    w.flag("ShowName", face.show_name);
    w.flag("ShowValue", face.show_value);
    w.value("IconSize", &num(face.icon_size));
}

fn stand_in(element: &Element) -> String {
    let (ground, words) = match &element.look {
        Look::Drawing {
            code: Some(code), ..
        } => return code.text.clone(),
        Look::Drawing { node, .. } => {
            let ground = match &node.fill {
                Some(Paint::Solid(colour)) => *colour,
                _ => Colour::TRANSPARENT,
            };
            let words = match &node.kind {
                Kind::Text(text) => text
                    .parts
                    .iter()
                    .filter_map(|part| match part {
                        Part::Words(words) => words.first().cloned(),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(""),
                _ => String::new(),
            };
            (ground, words)
        }
        _ => (super::model::CARD, String::new()),
    };
    let mut code = String::new();
    code.push_str(
        "<UserControl xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" \
         xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" x:Name=\"this\">\r\n",
    );
    let _ = writeln!(code, "  <Grid Background=\"{}\">\r", argb(ground));
    if !words.is_empty() {
        let _ = writeln!(
            code,
            "    <TextBlock HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\" \
             FontSize=\"22\" Foreground=\"#ffffffff\" Text=\"{}\" />\r",
            escaped(&words)
        );
    } else if !element.value.is_empty() {
        code.push_str(
            "    <TextBlock Margin=\"10,5,5,0\" VerticalAlignment=\"Top\" FontSize=\"14\" \
             Foreground=\"#ffffffff\" Text=\"{Binding ElementName=this, Path=DataContext.DataName}\" />\r\n",
        );
        code.push_str(
            "    <TextBlock HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\" \
             FontSize=\"24\" Foreground=\"#ffffffff\" Text=\"{Binding ElementName=this, \
             Path=DataContext.Value, StringFormat={}{0:F1}}\" />\r\n",
        );
    }
    code.push_str("  </Grid>\r\n</UserControl>");
    code
}

fn item(w: &mut Writer, element: &Element, z_order: usize, name: Option<&str>) {
    let (kind, item_type, font) = item_kind(element);
    w.line(&format!("<SettingsBase xsi:type=\"{kind}\">"));
    w.depth += 1;
    w.styled_font("_font", &font);
    w.value("itemType", item_type);
    w.value("X", &num(element.x));
    w.value("Y", &num(element.y));
    w.value("Height", &num(element.h));
    w.value("Width", &num(element.w));
    w.value("ZOrder", &z_order.to_string());
    w.value("Opacity", &num(element.opacity));
    w.flag("SnapToGrid", element.snap);
    w.value("GridSize", &num(element.grid));
    w.styled_font("font", &font);
    let bound = !element.value.is_empty();
    match &element.look {
        Look::Value(look) => {
            w.value("connection", &connection(&element.value));
            value_item(w, look);
        }
        Look::Ring(look) => {
            w.value("connection", &connection(&element.value));
            ring_item(w, look);
        }
        Look::Number(look) => {
            w.value("connection", &connection(&element.value));
            number_item(w, look);
        }
        Look::Name(look) => {
            w.value(
                "connection",
                &format!("{}\\Name", connection(&element.value)),
            );
            name_item(w, look, name);
        }
        Look::LogChart {
            chart,
            refresh,
            background,
        } => {
            w.value("connection", "LogDataControl");
            w.value("Title", chart);
            w.value("logTimespan", &refresh.to_string());
            w.value("configId", "-1");
            w.flag("showBackground", *background);
        }
        Look::Control { control, face, .. } => {
            w.value("connection", "InputControl");
            w.value(
                "InputId",
                element.value.strip_prefix("host/input/").unwrap_or(""),
            );
            w.value("ControllerId", control);
            w.value("FallbackName", name.unwrap_or(""));
            control_item(w, face);
        }
        Look::Fan { .. } | Look::Drawing { .. } => {
            w.value(
                "connection",
                &if bound {
                    connection(&element.value)
                } else {
                    "XamlControl".to_string()
                },
            );
            w.value("xamlCode", &stand_in(element));
        }
    }
    let automation =
        element.value.starts_with("host/input/") || element.value.starts_with("host/virtual/");
    if automation && !matches!(element.look, Look::Name(_) | Look::Control { .. }) {
        w.value("FallbackName", name.unwrap_or(""));
    }
    if let Ok(own) = serde_json::to_string(element) {
        let own = own
            .replace('\u{fffe}', "\\ufffe")
            .replace('\u{ffff}', "\\uffff");
        w.value(OWN_ENTRY, &own);
    }
    w.depth -= 1;
    w.line("</SettingsBase>");
}

pub fn write(
    page: &PageDef,
    elements: &[Element],
    name_of: &dyn Fn(&str) -> Option<String>,
) -> String {
    let mut w = Writer {
        out: String::new(),
        depth: 0,
    };
    w.line("<?xml version=\"1.0\" encoding=\"utf-8\"?>");
    w.line(
        "<SettingsGroup xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">",
    );
    w.depth += 1;
    w.value("Name", &page.name);
    w.value("GridSize", &num(page.grid));
    w.open("Items");
    for (place, element) in elements.iter().enumerate() {
        let name = (!element.value.is_empty())
            .then(|| name_of(&element.value))
            .flatten();
        item(&mut w, element, place + 1, name.as_deref());
    }
    w.close("Items");
    w.depth -= 1;
    w.line("</SettingsGroup>");
    format!("\u{feff}{}", w.out)
}
