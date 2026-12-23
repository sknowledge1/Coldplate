use std::collections::BTreeMap;

use serde_json::{Map, Number, Value, json};

use crate::folder::is_reading;

const LABEL: usize = 80;
const DRAWINGS: [&str; 5] = [
    "Bargraph",
    "CurveEdit",
    "LedTimelineHeader",
    "LedStrip",
    "ColorWheelControl",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    fn middle(&self) -> f64 {
        f64::from(self.y) + f64::from(self.height) / 2.
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Row {
    pub depth: usize,
    pub kind: &'static str,
    pub class: String,
    pub id: String,
    pub name: String,
    pub on: bool,
    pub hidden: bool,
    pub area: Option<Area>,
    pub value: Option<String>,
    pub toggle: Option<&'static str>,
    pub range: Option<[f64; 4]>,
    pub selected: Option<bool>,
}

impl Row {
    fn is_word(&self) -> bool {
        self.kind == "Text" && self.area.is_some() && !self.name.trim().is_empty()
    }
}

pub(crate) fn below(rows: &[Row], at: usize) -> &[Row] {
    let rest = &rows[at + 1..];
    let end = rest
        .iter()
        .position(|row| row.depth <= rows[at].depth)
        .unwrap_or(rest.len());
    &rest[..end]
}

fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn short(text: &str) -> String {
    let text = squeezed(text);
    let count = text.chars().count();
    if count <= LABEL {
        return text;
    }
    let start: String = text.chars().take(LABEL).collect();
    format!("{start}… ({count} characters)")
}

fn name_of(row: &Row) -> &str {
    if row.name.contains("AquaComputer.") {
        ""
    } else {
        &row.name
    }
}

fn first_word(rows: &[Row]) -> &str {
    rows.iter()
        .find(|row| row.is_word() && !is_reading(&row.name))
        .map_or("", |row| &row.name)
}

pub(crate) fn label(row: &Row, inside: &[Row]) -> String {
    let name = name_of(row);
    squeezed(if name.is_empty() {
        first_word(inside)
    } else {
        name
    })
}

fn beside<'a>(area: &Area, texts: &[(&'a str, Area)]) -> &'a str {
    let words = || texts.iter().filter(|(name, _)| !is_reading(name));
    let line = |other: &Area| (other.middle() - area.middle()).abs() <= 14.;
    let left = words()
        .filter(|(_, at)| line(at) && at.right() <= area.x + 6)
        .rev()
        .max_by_key(|(_, at)| at.x);
    let right = words()
        .filter(|(_, at)| line(at) && at.x >= area.right() - 4)
        .min_by_key(|(_, at)| at.x);
    let gap = right.map(|(_, at)| at.x - area.right());
    if let Some((name, at)) = left
        && (area.x - at.right() < 200 || gap.is_none_or(|gap| gap > 40))
    {
        return name;
    }
    if let Some((name, _)) = right
        && gap.is_some_and(|gap| gap <= 40)
    {
        return name;
    }
    words()
        .filter(|(_, at)| {
            (0..=45).contains(&(area.y - at.bottom()))
                && at.x < area.right()
                && at.right() > area.x - 40
        })
        .rev()
        .max_by_key(|(_, at)| (at.y, -(at.x - area.x).abs()))
        .or(right)
        .map_or("", |(name, _)| name)
}

struct Control {
    kind: &'static str,
    label: String,
    area: Area,
    on: bool,
    value: Option<Value>,
}

fn number(value: f64) -> Value {
    let value = if value.is_finite() {
        (value * 10_000.).round() / 10_000.
    } else {
        0.
    };
    if value.fract() == 0. && value.abs() < 1e15 {
        json!(value as i64)
    } else {
        Number::from_f64(value).map_or(Value::Null, Value::Number)
    }
}

fn controls(rows: &[Row]) -> Vec<Control> {
    let texts: Vec<(&str, Area)> = rows
        .iter()
        .filter(|row| row.is_word())
        .filter_map(|row| Some((row.name.as_str(), row.area?)))
        .collect();
    let mut found: Vec<Control> = vec![];
    let mut at = 0;
    while at < rows.len() {
        let row = &rows[at];
        let inside = below(rows, at);
        let past = at + 1 + inside.len();
        let class = row.class.as_str();
        let Some(area) = row.area.filter(|area| area.width >= 4 && area.height >= 4) else {
            let whole = matches!(class, "ScrollBar" | "NumericBox" | "ComboBox");
            at = if whole { past } else { at + 1 };
            continue;
        };
        let own = label(row, inside);
        let named = |own: String| {
            if own.is_empty() {
                beside(&area, &texts).to_owned()
            } else {
                own
            }
        };
        let mut next = past;
        let found_here = match (row.kind, class) {
            (_, "ContentTitle") => {
                for button in inside.iter().filter(|kid| kid.class == "SettingsButton") {
                    if let Some(area) = button.area {
                        found.push(Control {
                            kind: "icon",
                            label: "section menu".into(),
                            area,
                            on: button.on,
                            value: None,
                        });
                    }
                }
                None
            }
            (_, "PageTitle" | "ScrollBar" | "RepeatButton" | "Thumb") => None,
            (_, "NumericBox") => {
                let edit = inside.iter().find(|kid| kid.kind == "Edit");
                Some((
                    "number",
                    beside(&area, &texts).to_owned(),
                    area,
                    edit.and_then(|edit| edit.value.clone()).map(Value::String),
                ))
            }
            ("Edit", _) => Some((
                "text",
                beside(&area, &texts).to_owned(),
                area,
                row.value.clone().map(Value::String),
            )),
            ("Slider", _) => Some((
                "slider",
                beside(&area, &texts).to_owned(),
                area,
                row.range
                    .map(|range| Value::Array(range.map(number).into())),
            )),
            ("ComboBox", _) => Some((
                "choice",
                beside(&area, &texts).to_owned(),
                area,
                Some(Value::String(own)),
            )),
            (_, "LedTimelineItem") => {
                let grip = inside
                    .iter()
                    .filter(|kid| kid.class == "Thumb")
                    .filter_map(|kid| kid.area)
                    .rev()
                    .max_by_key(|area| area.width)
                    .unwrap_or(area);
                Some(("item", own, grip, None))
            }
            _ if row.id == "HeaderSite" => {
                Some(("strip", String::new(), area, row.toggle.map(Value::from)))
            }
            (_, "ImageToggleButton") => Some(("tile", own, area, None)),
            (_, "SettingsButton") => {
                let over = texts
                    .iter()
                    .find(|(_, at)| {
                        (area.x..area.right()).contains(&at.x)
                            && (at.middle() - area.middle()).abs() < 4.
                    })
                    .map_or("", |(name, _)| name);
                let known = !over.is_empty()
                    && found
                        .last()
                        .is_some_and(|last| last.kind == "icon" && last.label == over);
                let name = if over.is_empty() {
                    beside(&area, &texts)
                } else {
                    over
                };
                (!known).then(|| ("icon", name.to_owned(), area, None))
            }
            ("RadioButton" | "CheckBox", _) | ("Button", _)
                if row.kind != "Button" || row.toggle.is_some() =>
            {
                let kind = if row.kind == "RadioButton" {
                    "radio"
                } else {
                    "switch"
                };
                let state = row
                    .toggle
                    .map(Value::from)
                    .or_else(|| row.selected.map(Value::from));
                Some((kind, named(own), area, state))
            }
            ("Button", _) if row.id.starts_with("PART_") => None,
            ("Button", _) => {
                let name = named(own);
                let name = if name.is_empty() {
                    row.id.clone()
                } else {
                    name
                };
                Some(("button", name, area, None))
            }
            ("ListItem" | "TabItem", _) => {
                next = at + 1;
                Some(("item", own, area, row.selected.map(Value::from)))
            }
            _ => {
                next = at + 1;
                None
            }
        };
        if let Some((kind, label, area, value)) = found_here {
            found.push(Control {
                kind,
                label: squeezed(&label).chars().take(LABEL).collect(),
                area,
                on: row.on,
                value,
            });
        }
        at = next;
    }
    found
}

pub(crate) fn outline(rows: &[Row]) -> Vec<Value> {
    let mut lines: Vec<(Area, Value)> = vec![];
    let mut add = |kind: &str, label: &str, area: Area, extra: Map<String, Value>| {
        let mut line = vec![
            json!(kind),
            json!(label),
            json!(area.x),
            json!(area.y),
            json!(area.width),
            json!(area.height),
        ];
        if !extra.is_empty() {
            line.push(Value::Object(extra));
        }
        lines.push((area, Value::Array(line)));
    };
    for control in controls(rows) {
        let mut extra = Map::new();
        if let Some(value) = control.value {
            extra.insert("value".into(), value);
        }
        if !control.on {
            extra.insert("off".into(), true.into());
        }
        add(control.kind, &control.label, control.area, extra);
    }
    for (row, area) in rows.iter().filter_map(|row| Some((row, row.area?))) {
        if row.is_word() {
            add("text", &short(&row.name), area, Map::new());
        }
    }
    for (at, row) in rows.iter().enumerate() {
        if row.class == "ContentTitle"
            && let Some(area) = row.area
        {
            let title = below(rows, at).iter().find(|kid| kid.is_word());
            add(
                "section",
                title.map_or("", |kid| &kid.name),
                area,
                Map::new(),
            );
        }
    }
    for (row, area) in rows.iter().filter_map(|row| Some((row, row.area?))) {
        if row.kind == "Custom" && DRAWINGS.contains(&row.class.as_str()) {
            add("drawing", &row.class, area, Map::new());
        }
    }
    lines.sort_by_key(|(area, _)| (area.y, area.x));
    lines.into_iter().map(|(_, line)| line).collect()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    pub frame: Area,
    pub scrolled: i32,
    pub extent: i32,
}

impl View {
    fn ghost(&self, row: &Row) -> bool {
        let Some(area) = row.area else { return false };
        row.hidden
            && area.bottom() > self.frame.y + 3
            && area.y < self.frame.bottom() - 3
            && area.x < self.frame.right() - 26
    }
}

#[derive(Default)]
pub(crate) struct Sheet {
    ghosts: BTreeMap<usize, usize>,
    size: usize,
}

impl Sheet {
    pub fn look(&mut self, rows: &[Row], view: &View) {
        if self.size != rows.len() {
            self.ghosts.clear();
            self.size = rows.len();
        }
        for at in 0..rows.len() {
            if view.ghost(&rows[at]) {
                self.ghosts.insert(at, below(rows, at).len());
            }
        }
    }

    pub fn whole(&self, rows: &[Row], view: &View) -> Vec<Row> {
        let end = view.frame.bottom() + view.extent;
        let mut kept = vec![];
        let mut at = 0;
        while at < rows.len() {
            let mut row = rows[at].clone();
            if let Some(area) = &mut row.area {
                area.y += view.scrolled;
            }
            if self.ghosts.contains_key(&at) || row.area.is_some_and(|area| area.y >= end) {
                at += 1 + below(rows, at).len();
                continue;
            }
            kept.push(row);
            at += 1;
        }
        kept
    }
}

pub(crate) fn chosen(lines: &[Value]) -> &str {
    lines
        .iter()
        .find(|line| line[0] == "item" && line[6]["value"] == true)
        .and_then(|line| line[1].as_str())
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(depth: usize, kind: &'static str, class: &str, name: &str, at: [i32; 4]) -> Row {
        let [x, y, width, height] = at;
        Row {
            depth,
            kind,
            class: class.into(),
            name: name.into(),
            on: true,
            area: Some(Area {
                x,
                y,
                width,
                height,
            }),
            ..Row::default()
        }
    }

    fn fan_page() -> Vec<Row> {
        let mut rows = vec![
            row(0, "Pane", "ScrollViewer", "", [298, 31, 981, 868]),
            row(1, "Custom", "PageTitle", "", [298, 31, 981, 36]),
            row(2, "Text", "TextBlock", "Fan", [313, 35, 31, 28]),
            row(
                1,
                "ListItem",
                "ListBoxItem",
                "AquaComputer.Octo.Fan",
                [329, 84, 190, 79],
            ),
            row(2, "Text", "TextBlock", "Fan 1", [349, 99, 32, 19]),
            row(
                1,
                "ListItem",
                "ListBoxItem",
                "AquaComputer.Octo.Fan",
                [519, 84, 190, 79],
            ),
            row(2, "Text", "TextBlock", "Radiator", [539, 99, 34, 19]),
            row(1, "Custom", "ContentTitle", "", [313, 609, 1591, 30]),
            row(2, "Text", "TextBlock", "Fan setup", [328, 614, 65, 20]),
            row(2, "Custom", "SettingsButton", "", [1874, 617, 25, 15]),
            row(1, "Text", "TextBlock", "Name", [328, 664, 32, 15]),
            row(1, "Edit", "TextBox", "", [415, 659, 250, 25]),
            row(1, "Text", "TextBlock", "Minimum power", [328, 700, 80, 15]),
            row(1, "Custom", "NumericBox", "", [415, 695, 100, 25]),
            row(2, "Edit", "TextBox", "", [415, 695, 80, 25]),
            row(
                1,
                "Text",
                "TextBlock",
                "Sources/Computer/Processor",
                [328, 740, 80, 15],
            ),
        ];
        rows[3].selected = Some(false);
        rows[5].selected = Some(true);
        rows[11].value = Some("Radiator".into());
        rows[14].value = Some("30".into());
        rows
    }

    #[test]
    fn a_page_becomes_one_line_per_thing_from_top_to_bottom() {
        let lines = outline(&fan_page());
        assert_eq!(
            lines,
            [
                json!(["text", "Fan", 313, 35, 31, 28]),
                json!(["item", "Fan 1", 329, 84, 190, 79, {"value": false}]),
                json!(["item", "Radiator", 519, 84, 190, 79, {"value": true}]),
                json!(["text", "Fan 1", 349, 99, 32, 19]),
                json!(["text", "Radiator", 539, 99, 34, 19]),
                json!(["section", "Fan setup", 313, 609, 1591, 30]),
                json!(["text", "Fan setup", 328, 614, 65, 20]),
                json!(["icon", "section menu", 1874, 617, 25, 15]),
                json!(["text", "Name", 415, 659, 250, 25, {"value": "Radiator"}]),
                json!(["text", "Name", 328, 664, 32, 15]),
                json!(["number", "Minimum power", 415, 695, 100, 25, {"value": "30"}]),
                json!(["text", "Minimum power", 328, 700, 80, 15]),
                json!(["text", "Sources/Computer/Processor", 328, 740, 80, 15]),
            ]
        );
        assert_eq!(chosen(&lines), "Radiator");
    }

    #[test]
    fn a_long_page_is_put_together_and_hidden_things_stay_out() {
        let mut view = View {
            frame: Area {
                x: 298,
                y: 31,
                width: 981,
                height: 868,
            },
            scrolled: 0,
            extent: 700,
        };
        let mut rows = vec![
            row(0, "Text", "TextBlock", "Top", [328, 100, 80, 15]),
            row(0, "Custom", "Panel", "", [328, 200, 80, 40]),
            row(1, "Text", "TextBlock", "Hidden", [328, 205, 80, 15]),
            row(0, "Text", "TextBlock", "Bottom", [328, 1500, 80, 15]),
            row(0, "Text", "TextBlock", "Past the end", [328, 1700, 80, 15]),
        ];
        rows[1].hidden = true;
        rows[2].hidden = true;
        rows[3].hidden = true;
        let mut sheet = Sheet::default();
        sheet.look(&rows, &view);
        view.scrolled = 700;
        for row in &mut rows {
            row.area.as_mut().unwrap().y -= 700;
            row.hidden = row.name != "Bottom";
        }
        sheet.look(&rows, &view);
        let lines = outline(&sheet.whole(&rows, &view));
        assert_eq!(
            lines,
            [
                json!(["text", "Top", 328, 100, 80, 15]),
                json!(["text", "Bottom", 328, 1500, 80, 15]),
            ]
        );
    }
}
