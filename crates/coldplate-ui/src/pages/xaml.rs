use std::collections::HashMap;

use roxmltree::{Document, Node as Xml};

use super::drawing::{
    Align, Compare, Condition, DEPTH, Kind, Motion, Node, Paint, Part, Text, Tiles, Track,
};
use super::palette::{self, Colour};

#[derive(Debug, Clone, Copy)]
pub struct Defaults {
    pub size: f32,
    pub colour: Colour,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Translated {
    pub node: Node,
    pub approximate: bool,
    pub pictures: Vec<String>,
}

const KNOWN_PICTURES: [(&str, &str); 12] = [
    ("fans.png", "fan"),
    ("running_fan_black.png", "fan"),
    ("sensor.png", "thermometer"),
    ("flow.png", "flow"),
    ("pump.png", "pump"),
    ("pressure.png", "pressure"),
    ("controller_16.png", "controller"),
    ("alarm_icon_16.png", "bell"),
    ("relais_on_16.png", "switch-on"),
    ("relais_off_16.png", "switch-off"),
    ("acicon128.png", "drop"),
    ("acicon70.png", "drop"),
];

const TEMPLATE_DEPTH: usize = 8;
const TEMPLATE_BUDGET: usize = 256;

struct Reader<'a> {
    defaults: Defaults,
    words: HashMap<&'a str, Vec<String>>,
    templates: HashMap<&'a str, Xml<'a, 'a>>,
    following: Vec<&'a str>,
    followed: usize,
    depth: usize,
    approximate: bool,
    pictures: Vec<String>,
}

fn is_property(node: Xml) -> bool {
    node.tag_name().name().contains('.')
}

fn content<'a>(node: Xml<'a, 'a>) -> impl Iterator<Item = Xml<'a, 'a>> {
    node.children()
        .filter(|child| child.is_element() && !is_property(*child))
}

fn property<'a>(node: Xml<'a, 'a>, name: &str) -> Option<Xml<'a, 'a>> {
    let wanted = format!("{}.{name}", node.tag_name().name());
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == wanted)
}

fn attribute<'a>(node: Xml<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value())
}

fn number(text: &str) -> Option<f32> {
    text.trim()
        .parse()
        .ok()
        .filter(|value: &f32| value.is_finite())
}

fn resource(text: &str) -> Option<&str> {
    let inner = text.trim().strip_prefix('{')?.strip_suffix('}')?.trim();
    let name = inner
        .strip_prefix("StaticResource")
        .or_else(|| inner.strip_prefix("DynamicResource"))?;
    Some(name.trim())
}

fn clock(path: &str) -> Option<bool> {
    match path {
        "TimeNow" => Some(false),
        "TimeUtcNow" => Some(true),
        _ => None,
    }
}

fn binding_path(binding: &str) -> &str {
    binding_part(binding, "Path").unwrap_or_else(|| {
        let inner = binding.trim_start_matches('{').trim_start();
        let first = inner.strip_prefix("Binding").unwrap_or("");
        first.split([',', '}']).next().unwrap_or("").trim()
    })
}

fn time_parts(utc: bool, format: Option<&str>) -> Vec<Part> {
    let format = unquoted(format.unwrap_or("").trim());
    let format = format.strip_prefix("{}").unwrap_or(format);
    let time = |format: &str| Part::Time {
        utc,
        format: format.to_string(),
    };
    let mut parts = Vec::new();
    let mut rest = format;
    while let Some((before, inner, after)) = rest.split_once("{0").and_then(|(before, held)| {
        let (inner, after) = held.split_once('}')?;
        Some((before, inner, after))
    }) {
        if !before.is_empty() {
            parts.push(Part::Words(vec![before.to_string()]));
        }
        parts.push(time(inner.split_once(':').map_or("", |(_, inner)| inner)));
        rest = after;
    }
    if parts.is_empty() {
        return vec![time(format)];
    }
    if !rest.is_empty() {
        parts.push(Part::Words(vec![rest.to_string()]));
    }
    parts
}

fn quoted_part(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = &text[1..];
    let ends = inner.match_indices(quote).map(|(end, _)| end).find(|end| {
        let after = inner[end + 1..].trim_start();
        let held = &inner[..*end];
        held.matches('{').count() == held.matches('}').count()
            && (after.starts_with(',') || after.starts_with('}'))
    })?;
    Some(&text[..ends + 2])
}

fn unquoted(text: &str) -> &str {
    let mut letters = text.chars();
    match (letters.next(), letters.next_back()) {
        (Some(first @ ('\'' | '"')), Some(last)) if first == last => letters.as_str(),
        _ => text,
    }
}

fn binding_part<'a>(binding: &'a str, key: &str) -> Option<&'a str> {
    let mut depth = 0;
    let mut start = None;
    let bytes = binding.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ if depth == 1 && bytes[index..].starts_with(key.as_bytes()) => {
                let after = index + key.len();
                let before_ok = index == 0 || matches!(bytes[index - 1], b' ' | b',' | b'{');
                if before_ok && bytes.get(after) == Some(&b'=') {
                    start = Some(after + 1);
                    break;
                }
            }
            _ => {}
        }
        index += 1;
    }
    let start = start?;
    if let Some(quoted) = quoted_part(binding[start..].trim_start()) {
        return Some(quoted);
    }
    let mut depth = 0;
    let mut plain = false;
    for (offset, byte) in binding[start..].bytes().enumerate() {
        if std::mem::take(&mut plain) {
            continue;
        }
        match byte {
            b'\\' => plain = true,
            b'{' => depth += 1,
            b'}' if depth == 0 => return Some(binding[start..start + offset].trim()),
            b'}' => depth -= 1,
            b',' if depth == 0 => return Some(binding[start..start + offset].trim()),
            _ => {}
        }
    }
    Some(binding[start..].trim())
}

fn align(text: &str) -> Option<Align> {
    match text.trim() {
        "Left" | "Top" => Some(Align::Start),
        "Center" => Some(Align::Centre),
        "Right" | "Bottom" => Some(Align::End),
        "Stretch" => Some(Align::Stretch),
        _ => None,
    }
}

fn thickness(text: &str) -> [f32; 4] {
    let parts: Vec<f32> = text
        .split([',', ' '])
        .filter(|part| !part.is_empty())
        .filter_map(number)
        .collect();
    match parts[..] {
        [all] => [all; 4],
        [across, down] => [across, down, across, down],
        [left, top, right, bottom] => [left, top, right, bottom],
        _ => [0.0; 4],
    }
}

fn track(text: &str) -> Track {
    let text = text.trim();
    if text.eq_ignore_ascii_case("auto") {
        Track::Auto
    } else if let Some(share) = text.strip_suffix('*') {
        Track::Share(number(share).unwrap_or(1.0))
    } else {
        number(text).map_or(Track::Share(1.0), Track::Pixels)
    }
}

const GADGET_BACKGROUND: Colour = Colour::rgb(0x38_3838);

fn format_decimals(spec: &str) -> Option<Option<u8>> {
    let spec = spec.trim();
    let mut letters = spec.chars();
    let first = letters.next()?;
    if matches!(first, 'F' | 'f' | 'N' | 'n') {
        let places = letters.as_str();
        if places.is_empty() {
            return Some(Some(2));
        }
        return places.parse::<u8>().ok().map(|places| Some(places.min(6)));
    }
    if spec.chars().all(|c| matches!(c, '0' | '#' | '.' | ',')) {
        let places = spec.split_once('.').map_or(0, |(_, places)| places.len());
        return Some(Some(places.min(6) as u8));
    }
    None
}

fn comparison(binding: &str) -> Option<Condition> {
    let converter = resource(binding_part(binding, "Converter")?)?;
    let test = match converter {
        "CompareEqualConverter" => Compare::Equal,
        "CompareNotEqualConverter" | "CompareUnequalConverter" => Compare::NotEqual,
        "CompareSmallerConverter" | "CompareLessConverter" => Compare::Smaller,
        "CompareSmallerEqualConverter" | "CompareLessEqualConverter" => Compare::SmallerOrEqual,
        "CompareGreaterConverter" => Compare::Greater,
        "CompareGreaterEqualConverter" => Compare::GreaterOrEqual,
        _ => return None,
    };
    let than = binding_part(binding, "ConverterParameter")?.parse().ok()?;
    Some(Condition { test, than })
}

fn opposite(condition: Condition) -> Condition {
    let test = match condition.test {
        Compare::Equal => Compare::NotEqual,
        Compare::NotEqual => Compare::Equal,
        Compare::Smaller => Compare::GreaterOrEqual,
        Compare::SmallerOrEqual => Compare::Greater,
        Compare::Greater => Compare::SmallerOrEqual,
        Compare::GreaterOrEqual => Compare::Smaller,
    };
    Condition { test, ..condition }
}

fn trigger_condition(trigger: Xml) -> Option<Condition> {
    let binding = attribute(trigger, "Binding")?;
    let value = attribute(trigger, "Value").unwrap_or("True").trim();
    if let Some(condition) = comparison(binding) {
        return match value {
            "True" | "true" => Some(condition),
            "False" | "false" => Some(opposite(condition)),
            _ => None,
        };
    }
    let path = binding_part(binding, "Path")?;
    if path == "DataContext.Value" || path == "DataContext.Data.v" {
        return Some(Condition {
            test: Compare::Equal,
            than: value.parse().ok()?,
        });
    }
    None
}

impl<'a> Reader<'a> {
    fn colour(&mut self, text: &str) -> Option<Colour> {
        if let Some(name) = resource(text) {
            let known = palette::page_colour(name).or(match name {
                "BackgroundBrush" | "WindowBackgroundBrush" => Some(Colour::rgb(0x11_1111)),
                "ForegroundBrush" | "TextBrush" => Some(Colour::WHITE),
                "AccentColorBrush" | "HighlightBrush" => Some(Colour::rgb(0x04_BAF0)),
                _ => None,
            });
            if known.is_none() {
                self.approximate = true;
            }
            return known;
        }
        let parsed = Colour::parse(text);
        if parsed.is_none() {
            self.approximate = true;
        }
        parsed
    }

    fn condition(&mut self, trigger: Xml) -> Option<Condition> {
        let condition = trigger_condition(trigger)?;
        if condition.than.is_finite() {
            Some(condition)
        } else {
            self.approximate = true;
            None
        }
    }

    fn paint(&mut self, text: &str) -> Option<Paint> {
        self.colour(text)
            .filter(|colour| colour.alpha() > 0)
            .map(Paint::Solid)
    }

    fn brush_element(&mut self, brush: Xml<'a, 'a>) -> Option<Paint> {
        let opacity = attribute(brush, "Opacity").and_then(number).unwrap_or(1.0);
        match brush.tag_name().name() {
            "SolidColorBrush" => {
                let colour = self.colour(attribute(brush, "Color")?)?;
                Some(Paint::Solid(colour.faded(opacity)))
            }
            "LinearGradientBrush" => {
                let point = |name: &str, otherwise: (f32, f32)| {
                    attribute(brush, name)
                        .and_then(|text| {
                            let (x, y) = text.split_once(',')?;
                            Some((number(x)?, number(y)?))
                        })
                        .unwrap_or(otherwise)
                };
                let (from, to) = (
                    point("StartPoint", (0.0, 0.0)),
                    point("EndPoint", (1.0, 1.0)),
                );
                let mut stops: Vec<(f32, Colour)> = brush
                    .descendants()
                    .filter(|node| node.tag_name().name() == "GradientStop")
                    .filter_map(|stop| {
                        let colour = self.colour(attribute(stop, "Color")?)?;
                        let offset = attribute(stop, "Offset").and_then(number).unwrap_or(0.0);
                        Some((offset.clamp(0.0, 1.0), colour.faded(opacity)))
                    })
                    .collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                (!stops.is_empty()).then_some(Paint::Gradient { from, to, stops })
            }
            _ => {
                self.approximate = true;
                None
            }
        }
    }

    fn brush(&mut self, node: Xml<'a, 'a>, name: &str) -> Option<Paint> {
        let mut base = None;
        if let Some(text) = attribute(node, name) {
            base = self.paint(text);
        } else if let Some(holder) = property(node, name) {
            base = holder
                .children()
                .find(Xml::is_element)
                .and_then(|brush| self.brush_element(brush));
        }
        if base.is_none()
            && matches!(name, "Fill" | "Background")
            && let Some(style) = attribute(node, "Style")
        {
            match resource(style) {
                Some("GadgetBackgroundStyle") => base = Some(Paint::Solid(GADGET_BACKGROUND)),
                _ => self.approximate = true,
            }
        }
        let Some(style) =
            property(node, "Style").and_then(|holder| holder.children().find(Xml::is_element))
        else {
            return base;
        };
        for setter in style
            .children()
            .filter(|child| child.tag_name().name() == "Setter")
        {
            if attribute(setter, "Property") == Some(name)
                && let Some(value) = attribute(setter, "Value")
                && base.is_none()
            {
                base = self.paint(value);
            }
        }
        let mut rules = Vec::new();
        for trigger in style
            .descendants()
            .filter(|node| node.tag_name().name() == "DataTrigger")
        {
            let Some(condition) = self.condition(trigger) else {
                continue;
            };
            for setter in trigger
                .children()
                .filter(|child| child.tag_name().name() == "Setter")
            {
                if attribute(setter, "Property") == Some(name)
                    && let Some(colour) =
                        attribute(setter, "Value").and_then(|value| self.colour(value))
                {
                    rules.push((condition, colour));
                }
            }
        }
        if rules.is_empty() {
            return base;
        }
        let otherwise = match base {
            Some(Paint::Solid(colour)) => colour,
            _ => Colour::TRANSPARENT,
        };
        Some(Paint::ByValue { otherwise, rules })
    }

    fn motion(&mut self, node: Xml<'a, 'a>) -> Motion {
        let mut motion = Motion::Still;
        for animation in node.descendants().filter(|inner| {
            inner.tag_name().name().ends_with("Animation")
                || inner.tag_name().name().ends_with("AnimationUsingKeyFrames")
        }) {
            let owner = animation.ancestors().find(|ancestor| {
                ancestor.is_element() && !is_property(*ancestor) && is_visual(*ancestor)
            });
            if owner != Some(node) {
                continue;
            }
            let target = attribute(animation, "Storyboard.TargetProperty").unwrap_or("");
            if target.contains("Opacity") {
                motion = Motion::Blink;
            } else if target.contains("Angle") {
                motion = Motion::Spin;
            } else {
                self.approximate = true;
            }
        }
        motion
    }

    fn shown_when(&mut self, node: Xml<'a, 'a>) -> Option<Condition> {
        let style = property(node, "Style")?.children().find(Xml::is_element)?;
        let hidden = |value: &str| matches!(value.trim(), "Collapsed" | "Hidden");
        let starts_hidden = attribute(node, "Visibility").is_some_and(hidden)
            || style
                .children()
                .filter(|child| child.tag_name().name() == "Setter")
                .any(|setter| {
                    attribute(setter, "Property") == Some("Visibility")
                        && attribute(setter, "Value").is_some_and(hidden)
                });
        for trigger in style
            .descendants()
            .filter(|node| node.tag_name().name() == "DataTrigger")
        {
            let Some(condition) = self.condition(trigger) else {
                continue;
            };
            for setter in trigger
                .children()
                .filter(|child| child.tag_name().name() == "Setter")
            {
                if attribute(setter, "Property") != Some("Visibility") {
                    continue;
                }
                let hides = attribute(setter, "Value").is_some_and(hidden);
                return match (starts_hidden, hides) {
                    (true, false) => Some(condition),
                    (false, true) => Some(opposite(condition)),
                    _ => None,
                };
            }
        }
        None
    }

    fn text_parts(&mut self, text: &str) -> Vec<Part> {
        let trimmed = text.trim();
        if !trimmed.starts_with('{') || trimmed.starts_with("{}") {
            let plain = trimmed.strip_prefix("{}").unwrap_or(text);
            return vec![Part::Words(vec![plain.to_string()])];
        }
        if let Some(converter) = binding_part(trimmed, "Converter").and_then(resource)
            && converter == "LanguageConverter"
        {
            let words = binding_part(trimmed, "ConverterParameter")
                .and_then(resource)
                .and_then(|key| self.words.get(key).cloned());
            if let Some(words) = words {
                return vec![Part::Words(words)];
            }
        }
        if let Some(utc) = clock(binding_path(trimmed)) {
            return time_parts(utc, binding_part(trimmed, "StringFormat"));
        }
        match binding_part(trimmed, "Path") {
            Some("DataContext.DataName" | "DataContext.Name") => vec![Part::Name],
            Some("DataContext.Data.v" | "DataContext.Value") => {
                match binding_part(trimmed, "StringFormat") {
                    Some(format) => self.formatted(format),
                    None => vec![Part::Number { decimals: None }],
                }
            }
            Some("DataContext.Unit" | "DataContext.Data.Unit") => vec![Part::Unit],
            _ => {
                self.approximate = true;
                let fallback = unquoted(binding_part(trimmed, "FallbackValue").unwrap_or(""));
                vec![Part::Words(vec![fallback.to_string()])]
            }
        }
    }

    fn formatted(&mut self, format: &str) -> Vec<Part> {
        let format = format.trim_matches(['\'', '"']);
        let format = format.strip_prefix("{}").unwrap_or(format);
        let place = format
            .find("{0")
            .and_then(|open| Some((open, open + format[open..].find('}')?)));
        let Some((open, close)) = place else {
            self.approximate = true;
            return vec![Part::Number { decimals: None }];
        };
        let decimals = match &format[open + 2..close] {
            "" => None,
            spec => {
                let decimals = spec.strip_prefix(':').and_then(format_decimals);
                if decimals.is_none() {
                    self.approximate = true;
                }
                decimals.flatten()
            }
        };
        let mut parts = Vec::new();
        let (before, after) = (&format[..open], &format[close + 1..]);
        if !before.is_empty() {
            parts.push(Part::Words(vec![before.to_string()]));
        }
        parts.push(Part::Number { decimals });
        if !after.is_empty() {
            parts.push(Part::Words(vec![after.to_string()]));
        }
        parts
    }

    fn text_block(&mut self, node: Xml<'a, 'a>) -> Kind {
        let mut parts = Vec::new();
        if let Some(text) = attribute(node, "Text") {
            parts = self.text_parts(text);
        } else if let Some(holder) = property(node, "Text") {
            let multi = holder
                .children()
                .find(|child| child.tag_name().name() == "MultiBinding");
            let binding = holder
                .children()
                .find(|child| child.tag_name().name() == "Binding");
            if let Some(multi) = multi {
                if attribute(multi, "Converter").and_then(resource) != Some("UnitConverter") {
                    self.approximate = true;
                }
                let parameter = attribute(multi, "ConverterParameter");
                let decimals = parameter
                    .and_then(|text| text.trim().parse::<u8>().ok())
                    .map(|decimals| decimals.min(6));
                if parameter.is_some() && decimals.is_none() {
                    self.approximate = true;
                }
                parts = vec![
                    Part::Number { decimals },
                    Part::Words(vec![" ".to_string()]),
                    Part::Unit,
                ];
            } else if let Some(binding) = binding {
                let path = attribute(binding, "Path").unwrap_or("");
                parts = match clock(path) {
                    Some(utc) => time_parts(utc, attribute(binding, "StringFormat")),
                    None => self.text_parts(&format!("{{Binding Path={path}}}")),
                };
            }
        } else {
            let mut words = String::new();
            for child in node.children() {
                if child.is_text() {
                    words.push_str(child.text().unwrap_or("").trim());
                } else if child.tag_name().name() == "Run" {
                    words.push_str(attribute(child, "Text").or(child.text()).unwrap_or(""));
                } else if child.tag_name().name() == "LineBreak" {
                    words.push('\n');
                }
            }
            if !words.is_empty() {
                parts = vec![Part::Words(vec![words])];
            }
        }

        let turns = property(node, "LayoutTransform")
            .or_else(|| property(node, "RenderTransform"))
            .and_then(|holder| {
                holder
                    .descendants()
                    .find(|inner| inner.tag_name().name() == "RotateTransform")
            })
            .and_then(|rotate| attribute(rotate, "Angle").and_then(number))
            .map_or(0, |angle| {
                ((angle / 90.0).round() as i32).rem_euclid(4) as u8
            });
        let weight = attribute(node, "FontWeight").unwrap_or("");
        Kind::Text(Text {
            parts,
            size: attribute(node, "FontSize")
                .and_then(number)
                .unwrap_or(self.defaults.size),
            colour: self
                .brush(node, "Foreground")
                .or(Some(Paint::Solid(self.defaults.colour))),
            bold: matches!(
                weight,
                "Bold" | "SemiBold" | "DemiBold" | "ExtraBold" | "Black"
            ),
            turns,
            wrap: attribute(node, "TextWrapping").is_some_and(|wrap| wrap.starts_with("Wrap")),
            align: attribute(node, "TextAlignment")
                .and_then(align)
                .unwrap_or(Align::Stretch),
        })
    }

    fn picture(&mut self, node: Xml<'a, 'a>) -> Kind {
        let source = attribute(node, "Source").unwrap_or("");
        let file = source
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(&(_, icon)) = KNOWN_PICTURES.iter().find(|(name, _)| *name == file) {
            return Kind::Icon {
                name: icon.to_string(),
            };
        }
        let path = source
            .strip_prefix("file:///")
            .or_else(|| source.strip_prefix("file://"))
            .unwrap_or(source)
            .to_string();
        if !path.is_empty() {
            self.pictures.push(path.clone());
        }
        Kind::Image { path }
    }

    fn icon_name(kind: &str) -> &'static str {
        let lower = kind.to_ascii_lowercase();
        let has = |word: &str| lower.contains(word);
        if has("check") || has("done") || has("success") {
            "check-circle"
        } else if has("alert") || has("warn") || has("error") || has("exclam") {
            "warning"
        } else if has("fan") {
            "fan"
        } else if has("bell") || has("alarm") {
            "bell"
        } else if has("therm") || has("temp") {
            "thermometer"
        } else if has("water") || has("drop") || has("flow") {
            "drop"
        } else if has("gauge") || has("speed") {
            "gauge"
        } else if has("power") || has("flash") || has("bolt") {
            "bolt"
        } else {
            "dot"
        }
    }

    fn definitions(node: Xml<'a, 'a>, list: &str, size: &str) -> Vec<Track> {
        property(node, list)
            .map(|holder| {
                holder
                    .children()
                    .filter(Xml::is_element)
                    .map(|definition| attribute(definition, size).map_or(Track::Share(1.0), track))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn children(&mut self, node: Xml<'a, 'a>) -> Vec<Node> {
        content(node)
            .filter_map(|child| self.element(child))
            .collect()
    }

    fn element(&mut self, xml: Xml<'a, 'a>) -> Option<Node> {
        if attribute(xml, "Visibility")
            .is_some_and(|value| matches!(value.trim(), "Collapsed" | "Hidden"))
            && property(xml, "Style").is_none()
        {
            return None;
        }
        if self.depth >= DEPTH {
            self.approximate = true;
            return None;
        }
        self.depth += 1;
        let node = self.visible_element(xml);
        self.depth -= 1;
        node
    }

    fn visible_element(&mut self, xml: Xml<'a, 'a>) -> Option<Node> {
        let name = xml.tag_name().name();
        let mut node = Node {
            width: attribute(xml, "Width").and_then(number),
            height: attribute(xml, "Height").and_then(number),
            margin: attribute(xml, "Margin").map_or([0.0; 4], thickness),
            across: attribute(xml, "HorizontalAlignment")
                .and_then(align)
                .unwrap_or(Align::Stretch),
            down: attribute(xml, "VerticalAlignment")
                .and_then(align)
                .unwrap_or(Align::Stretch),
            row: attribute(xml, "Grid.Row")
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or(0),
            column: attribute(xml, "Grid.Column")
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or(0),
            more_rows: attribute(xml, "Grid.RowSpan")
                .and_then(|text| text.trim().parse::<u16>().ok())
                .map_or(0, |span| span.saturating_sub(1)),
            more_columns: attribute(xml, "Grid.ColumnSpan")
                .and_then(|text| text.trim().parse::<u16>().ok())
                .map_or(0, |span| span.saturating_sub(1)),
            opacity: attribute(xml, "Opacity").and_then(number).unwrap_or(1.0),
            show: self.shown_when(xml),
            motion: self.motion(xml),
            ..Node::default()
        };
        if let Some(left) = attribute(xml, "Canvas.Left").and_then(number) {
            node.margin[0] += left;
            node.across = Align::Start;
        }
        if let Some(top) = attribute(xml, "Canvas.Top").and_then(number) {
            node.margin[1] += top;
            node.down = Align::Start;
        }

        match name {
            "Grid" => {
                let rows = Self::definitions(xml, "RowDefinitions", "Height");
                let columns = Self::definitions(xml, "ColumnDefinitions", "Width");
                if !rows.is_empty() || !columns.is_empty() {
                    node.kind = Kind::Grid { rows, columns };
                }
                node.fill = self.brush(xml, "Background");
                node.children = self.children(xml);
            }
            "Canvas" | "DockPanel" | "UniformGrid" | "Viewbox" | "UserControl"
            | "ContentPresenter" | "ScrollViewer" => {
                if !matches!(name, "Canvas" | "Viewbox" | "UserControl") {
                    self.approximate = true;
                }
                node.fill = self.brush(xml, "Background");
                node.children = self.children(xml);
                if name == "Canvas" {
                    for child in &mut node.children {
                        if child.across == Align::Stretch {
                            child.across = Align::Start;
                        }
                        if child.down == Align::Stretch {
                            child.down = Align::Start;
                        }
                    }
                }
            }
            "StackPanel" => {
                node.kind = Kind::Stack {
                    sideways: attribute(xml, "Orientation") == Some("Horizontal"),
                    wrap: None,
                };
                node.fill = self.brush(xml, "Background");
                node.children = self.children(xml);
            }
            "WrapPanel" => {
                node.kind = Kind::Stack {
                    sideways: attribute(xml, "Orientation") != Some("Vertical"),
                    wrap: Some(Tiles {
                        width: attribute(xml, "ItemWidth").and_then(number),
                        height: attribute(xml, "ItemHeight").and_then(number),
                    }),
                };
                node.fill = self.brush(xml, "Background");
                node.children = self.children(xml);
            }
            "Border" => {
                node.fill = self.brush(xml, "Background");
                node.stroke = self.brush(xml, "BorderBrush");
                let edge = attribute(xml, "BorderThickness").map_or([0.0; 4], thickness);
                node.stroke_width = edge.into_iter().fold(0.0, f32::max);
                node.radius = attribute(xml, "CornerRadius").map_or(0.0, |text| thickness(text)[0]);
                let padding = attribute(xml, "Padding").map_or([0.0; 4], thickness);
                node.children = self.children(xml);
                for child in &mut node.children {
                    for side in 0..4 {
                        child.margin[side] += padding[side] + edge[side];
                    }
                }
            }
            "Rectangle" | "Ellipse" => {
                node.kind = if name == "Ellipse" {
                    Kind::Ellipse
                } else {
                    Kind::Rectangle
                };
                node.fill = self.brush(xml, "Fill");
                node.stroke = self.brush(xml, "Stroke");
                node.stroke_width = attribute(xml, "StrokeThickness")
                    .and_then(number)
                    .unwrap_or(if node.stroke.is_some() { 1.0 } else { 0.0 });
                node.radius = attribute(xml, "RadiusX").and_then(number).unwrap_or(0.0);
            }
            "Polygon" | "Polyline" | "Line" => {
                let end = |x: &str, y: &str| {
                    let at = |name: &str| attribute(xml, name).and_then(number).unwrap_or(0.0);
                    (at(x), at(y))
                };
                let points: Vec<(f32, f32)> = if name == "Line" {
                    vec![end("X1", "Y1"), end("X2", "Y2")]
                } else {
                    attribute(xml, "Points")
                        .unwrap_or("")
                        .split_whitespace()
                        .filter_map(|pair| {
                            let (x, y) = pair.split_once(',')?;
                            Some((number(x)?, number(y)?))
                        })
                        .collect()
                };
                let reach = points
                    .iter()
                    .fold((1.0_f32, 1.0_f32), |a, b| (a.0.max(b.0), a.1.max(b.1)));
                node.width.get_or_insert(reach.0);
                node.height.get_or_insert(reach.1);
                if node.across == Align::Stretch {
                    node.across = Align::Start;
                }
                if node.down == Align::Stretch {
                    node.down = Align::Start;
                }
                node.kind = Kind::Polygon {
                    points: points
                        .into_iter()
                        .map(|(x, y)| (x / reach.0, y / reach.1))
                        .collect(),
                };
                node.fill = self.brush(xml, "Fill");
                node.stroke = self.brush(xml, "Stroke");
                node.stroke_width = attribute(xml, "StrokeThickness")
                    .and_then(number)
                    .unwrap_or(0.0);
            }
            "TextBlock" | "Label" => {
                if name == "Label" {
                    let words = attribute(xml, "Content").unwrap_or("");
                    node.kind = Kind::Text(Text {
                        parts: self.text_parts(words),
                        size: attribute(xml, "FontSize")
                            .and_then(number)
                            .unwrap_or(self.defaults.size),
                        colour: self
                            .brush(xml, "Foreground")
                            .or(Some(Paint::Solid(self.defaults.colour))),
                        ..Text::default()
                    });
                } else {
                    node.kind = self.text_block(xml);
                }
            }
            "Image" => {
                node.kind = self.picture(xml);
                if node.motion == Motion::Still
                    && xml
                        .descendants()
                        .any(|inner| inner.tag_name().name() == "RotateTransform")
                    && xml.ancestors().last().is_some_and(|root| {
                        root.descendants()
                            .any(|inner| inner.tag_name().name() == "DoubleAnimation")
                    })
                {
                    node.motion = Motion::Spin;
                }
            }
            "ContentControl" => return self.content_control(xml, node),
            _ if name.starts_with("PackIcon") => {
                node.kind = Kind::Icon {
                    name: Self::icon_name(attribute(xml, "Kind").unwrap_or("")).to_string(),
                };
                node.fill = attribute(xml, "Foreground").and_then(|text| self.paint(text));
            }
            _ => {
                self.approximate = true;
                node.children = self.children(xml);
                if node.children.is_empty() {
                    return None;
                }
            }
        }
        Some(node)
    }

    fn content_control(&mut self, xml: Xml<'a, 'a>, mut node: Node) -> Option<Node> {
        let style =
            property(xml, "Style").and_then(|holder| holder.children().find(Xml::is_element));
        let mut choices = Vec::new();
        if let Some(style) = style {
            for trigger in style
                .descendants()
                .filter(|inner| inner.tag_name().name() == "DataTrigger")
            {
                let Some(condition) = self.condition(trigger) else {
                    continue;
                };
                for setter in trigger
                    .children()
                    .filter(|child| child.tag_name().name() == "Setter")
                {
                    if attribute(setter, "Property") != Some("ContentTemplate") {
                        continue;
                    }
                    let Some(key) = attribute(setter, "Value").and_then(resource) else {
                        continue;
                    };
                    let Some(template) = self.templates.get(key).copied() else {
                        continue;
                    };
                    if self.following.contains(&key)
                        || self.following.len() >= TEMPLATE_DEPTH
                        || self.followed >= TEMPLATE_BUDGET
                    {
                        self.approximate = true;
                        continue;
                    }
                    self.followed += 1;
                    self.following.push(key);
                    let drawn = content(template)
                        .next()
                        .and_then(|inner| self.element(inner));
                    self.following.pop();
                    if let Some(mut drawn) = drawn {
                        drawn.show = Some(condition);
                        choices.push(drawn);
                    }
                }
            }
        }
        if choices.is_empty() {
            choices = self.children(xml);
        }
        if choices.is_empty() {
            return None;
        }
        if node.motion != Motion::Still {
            for choice in &mut choices {
                choice.motion = node.motion;
            }
        }
        node.children = choices;
        Some(node)
    }
}

fn is_visual(node: Xml) -> bool {
    !matches!(
        node.tag_name().name(),
        "Style"
            | "Setter"
            | "DataTrigger"
            | "EventTrigger"
            | "Trigger"
            | "BeginStoryboard"
            | "Storyboard"
            | "DataTemplate"
            | "ControlTemplate"
            | "RotateTransform"
            | "TransformGroup"
    ) && !node.tag_name().name().contains("Animation")
        && !node.tag_name().name().contains("KeyFrame")
}

pub fn draws_something(node: &Node) -> bool {
    let own = match &node.kind {
        Kind::Text(text) => !text.parts.is_empty(),
        Kind::Icon { .. } | Kind::Image { .. } => true,
        _ => node.fill.is_some() || (node.stroke.is_some() && node.stroke_width > 0.0),
    };
    own || node.children.iter().any(draws_something)
}

pub fn translate(code: &str, defaults: Defaults) -> Result<Translated, String> {
    let document = Document::parse(code).map_err(|error| error.to_string())?;
    let root = document.root_element();
    let mut reader = Reader {
        defaults,
        words: HashMap::new(),
        templates: HashMap::new(),
        following: Vec::new(),
        followed: 0,
        depth: 1,
        approximate: false,
        pictures: Vec::new(),
    };
    if let Some(resources) = property(root, "Resources") {
        for entry in resources.children().filter(Xml::is_element) {
            let Some(key) = attribute(entry, "Key") else {
                continue;
            };
            match entry.tag_name().name() {
                "Array" => {
                    let words = entry
                        .children()
                        .filter(Xml::is_element)
                        .map(|word| word.text().unwrap_or("").to_string())
                        .collect();
                    reader.words.insert(key, words);
                }
                "DataTemplate" => {
                    reader.templates.insert(key, entry);
                }
                _ => {}
            }
        }
    }
    let frame = matches!(root.tag_name().name(), "UserControl" | "Page" | "Window");
    let node = if frame {
        let mut node = Node {
            fill: reader.brush(root, "Background"),
            children: reader.children(root),
            ..Node::default()
        };
        if node.fill.is_none() && node.children.len() == 1 {
            node = node.children.remove(0);
        }
        node
    } else {
        reader.element(root).unwrap_or_default()
    };
    Ok(Translated {
        node,
        approximate: reader.approximate,
        pictures: reader.pictures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(text: &str) -> Vec<Part> {
        let defaults = Defaults {
            size: 12.0,
            colour: Colour::WHITE,
        };
        let text = text.replace('&', "&amp;").replace('"', "&quot;");
        let read = translate(&format!("<TextBlock Text=\"{text}\"/>"), defaults).expect("code");
        match read.node.kind {
            Kind::Text(text) => text.parts,
            _ => panic!("no text"),
        }
    }

    fn words(text: &str) -> Part {
        Part::Words(vec![text.to_string()])
    }

    fn time(utc: bool, format: &str) -> Part {
        Part::Time {
            utc,
            format: format.to_string(),
        }
    }

    #[test]
    fn a_format_keeps_the_words_around_its_value() {
        let number = |decimals| Part::Number { decimals };
        for (format, expected) in [
            (
                "'Pump's {0:F1} rpm'",
                vec![words("Pump's "), number(Some(1)), words(" rpm")],
            ),
            (
                "'Status: {0:F1} 'C'",
                vec![words("Status: "), number(Some(1)), words(" 'C")],
            ),
            ("{}{0:F1}", vec![number(Some(1))]),
            ("'{}{0:F0}, now'", vec![number(Some(0)), words(", now")]),
        ] {
            let text = format!("{{Binding Path=DataContext.Value, StringFormat={format}}}");
            assert_eq!(parts(&text), expected, "{format}");
        }
    }

    #[test]
    fn a_time_takes_its_format_in_every_way_of_writing() {
        for (binding, expected) in [
            ("Path=TimeNow", vec![time(false, "")]),
            ("TimeUtcNow", vec![time(true, "")]),
            (
                "Path=TimeNow, StringFormat='dddd, d MMMM'",
                vec![time(false, "dddd, d MMMM")],
            ),
            (
                "Path=TimeNow, StringFormat=\"HH:mm:ss\"",
                vec![time(false, "HH:mm:ss")],
            ),
            (
                "StringFormat=HH:mm, Path=TimeNow",
                vec![time(false, "HH:mm")],
            ),
            (
                "Path=TimeNow, StringFormat='{}{0:HH 'h'} - {0:mm}!'",
                vec![
                    time(false, "HH 'h'"),
                    words(" - "),
                    time(false, "mm"),
                    words("!"),
                ],
            ),
        ] {
            assert_eq!(
                parts(&format!("{{Binding {binding}}}")),
                expected,
                "{binding}"
            );
        }
    }

    #[test]
    fn times_and_wrapping_rows_are_stored_in_a_form_older_versions_read() {
        let time = Part::Time {
            utc: true,
            format: "HH:mm".into(),
        };
        let words = Part::Words(vec!["at ".into()]);
        let wrap = |wrap| Kind::Stack {
            sideways: true,
            wrap,
        };
        let row = Node {
            kind: wrap(Some(Tiles::default())),
            children: vec![Node::text(vec![words, time], 12.0)],
            ..Node::default()
        };
        let stored = serde_json::to_value(&row).unwrap();
        assert_eq!(
            stored,
            serde_json::json!({
                "kind": { "stack": { "sideways": true, "wrap": {} } },
                "children": [{ "kind": { "text": {
                    "parts": [{ "words": ["at "] }, { "words": [] }],
                    "size": 12.0,
                    "times": [{ "part": 1, "utc": true, "format": "HH:mm" }]
                } } }]
            })
        );
        assert_eq!(serde_json::from_value::<Node>(stored).unwrap(), row);
        let plain = serde_json::to_value(wrap(None)).unwrap();
        assert_eq!(plain, serde_json::json!({ "stack": { "sideways": true } }));
    }
}
