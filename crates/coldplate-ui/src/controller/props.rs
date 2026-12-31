use std::rc::Rc;

use slint::{Model, ModelRc, SharedString, VecModel};

use crate::PropRow;
use crate::i18n::tr;
use crate::pages::icons;
use crate::pages::palette::Colour;
use crate::region;

fn color(colour: Colour) -> slint::Color {
    slint::Color::from_argb_u8(colour.alpha(), colour.red(), colour.green(), colour.blue())
}

pub fn heading_row(label: &str) -> PropRow {
    PropRow {
        label: label.into(),
        kind: 0,
        ..PropRow::default()
    }
}

const TAB: &str = "tab";

pub fn tab_row(label: &str) -> PropRow {
    PropRow {
        key: TAB.into(),
        ..heading_row(label)
    }
}

pub fn tabs(rows: Vec<PropRow>) -> Vec<(SharedString, Vec<PropRow>)> {
    let mut tabs: Vec<(SharedString, Vec<PropRow>)> = Vec::new();
    for row in rows {
        if row.key == TAB {
            tabs.push((row.label, Vec::new()));
        } else if let Some((_, rows)) = tabs.last_mut() {
            rows.push(row);
        }
    }
    tabs
}

pub fn number_row(
    key: &str,
    label: &str,
    value: f64,
    scale: i32,
    decimals: i32,
    range: (f64, f64),
) -> PropRow {
    let scaled = |value: f64| (value * f64::from(scale)).round().clamp(-2.0e9, 2.0e9) as i32;
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 1,
        number: scaled(value),
        scale,
        decimals,
        minimum: scaled(range.0),
        maximum: scaled(range.1),
        ..PropRow::default()
    }
}

pub fn strict_row(
    key: &str,
    label: &str,
    value: f64,
    scale: i32,
    decimals: i32,
    range: (f64, f64),
) -> PropRow {
    refusing(number_row(key, label, value, scale, decimals, range))
}

pub const WIDE: (f64, f64) = (-9_999_999.0, 9_999_999.0);

pub fn decimal_text(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    match text.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_string(),
        _ => text,
    }
}

pub fn typed_decimal(text: &str, old: f64, range: (f64, f64), places: usize) -> Option<f64> {
    let (low, high) = range;
    let by = match text.split_once(' ') {
        Some(("up", by)) => by.parse::<f64>().ok(),
        Some(("down", by)) => by.parse::<f64>().ok().map(|by| -by),
        _ => None,
    };
    if let Some(by) = by {
        return Some((old + by).clamp(low, high));
    }
    let number: f64 = text.trim().replace(',', ".").parse().ok()?;
    let unit = 10f64.powi(places as i32);
    let number = (number * unit).round() / unit;
    (low..=high).contains(&number).then_some(number)
}

pub fn decimal_row(key: &str, label: &str, value: f64, places: usize) -> PropRow {
    PropRow {
        kind: 15,
        ..text_row(key, label, &decimal_text(value, places))
    }
}

pub fn with_slider(row: PropRow, most: f64) -> PropRow {
    PropRow {
        slider: (most * f64::from(row.scale)).round() as i32,
        ..row
    }
}

pub fn sound_row(key: &str, label: &str, among: &[&str], choice: usize) -> PropRow {
    PropRow {
        on: true,
        ..picker_row(key, label, among, choice)
    }
}

pub fn source_row(key: &str, name: &str, place: &str, missing: bool, removable: bool) -> PropRow {
    PropRow {
        kind: 16,
        on: missing,
        refuse: !removable,
        ..text_row(key, name, place)
    }
}

pub fn read_row(key: &str, name: &str, place: &str, reading: Option<String>) -> PropRow {
    PropRow {
        help: reading.as_deref().unwrap_or_default().into(),
        ..source_row(key, name, place, reading.is_none(), false)
    }
}

pub fn add_row(key: &str, label: &str, button: &str, opens: &str) -> PropRow {
    PropRow {
        kind: 19,
        help: opens.into(),
        ..text_row(key, label, button)
    }
}

/// `ends` offers the end of the day too.
pub fn clock_row(key: &str, label: &str, seconds: u32, ends: bool) -> PropRow {
    let text = region::clock_text(seconds, region::day_halves().as_ref());
    PropRow {
        kind: 20,
        number: seconds as i32,
        refuse: !ends,
        ..text_row(key, label, &text)
    }
}

pub fn days_row(key: &str, label: &str, names: &[&str], days: u8) -> PropRow {
    PropRow {
        kind: 21,
        number: i32::from(days),
        ..choice_row(key, label, names, 0)
    }
}

pub fn table_row(place: usize, (input, output): (f64, f64), removable: bool) -> PropRow {
    let numbers = [input, output].map(|number| decimal_text(number, 4));
    let label = (place + 1).to_string();
    PropRow {
        kind: 17,
        refuse: !removable,
        ..choice_row(
            &format!("point{place}"),
            &label,
            &numbers.each_ref().map(String::as_str),
            0,
        )
    }
}

pub fn chart_row(label: &str, commands: &str) -> PropRow {
    PropRow {
        kind: 18,
        ..text_row("", label, commands)
    }
}

pub fn drawn_picker_row(
    key: &str,
    label: &str,
    among: &[&str],
    drawings: &[&str],
    choice: usize,
) -> PropRow {
    PropRow {
        kind: 8,
        on: true,
        details: choices(drawings),
        ..choice_row(key, label, among, choice)
    }
}

pub fn with_help(row: PropRow, help: &str) -> PropRow {
    PropRow {
        help: help.into(),
        ..row
    }
}

pub fn refusing(row: PropRow) -> PropRow {
    PropRow {
        refuse: true,
        ..row
    }
}

pub fn scale_row(scale: f64) -> PropRow {
    PropRow {
        step: 100,
        ..refusing(number_row(
            "scale",
            &tr("Output scale"),
            scale,
            1000,
            3,
            (0.0, 10.0),
        ))
    }
}

pub fn text_row(key: &str, label: &str, text: &str) -> PropRow {
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 2,
        text: text.into(),
        ..PropRow::default()
    }
}

/// A text with a button beside it, which reports `key` with `-pick` added.
pub fn picked_row(key: &str, label: &str, text: &str, button: &str) -> PropRow {
    PropRow {
        details: choices(&[button]),
        ..text_row(key, label, text)
    }
}

pub fn switch_row(key: &str, label: &str, on: bool) -> PropRow {
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 3,
        on,
        ..PropRow::default()
    }
}

pub fn colour_row(key: &str, label: &str, colour: Colour) -> PropRow {
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 4,
        colour: color(colour),
        text: colour.to_string().into(),
        ..PropRow::default()
    }
}

fn choices(choices: &[&str]) -> ModelRc<SharedString> {
    let choices: Vec<SharedString> = choices.iter().map(|choice| (*choice).into()).collect();
    ModelRc::from(Rc::new(VecModel::from(choices)))
}

pub fn choice_row(key: &str, label: &str, among: &[&str], choice: usize) -> PropRow {
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 5,
        choices: choices(among),
        choice: choice as i32,
        text: among.join("\u{1f}").into(),
        ..PropRow::default()
    }
}

pub fn radio_row(key: &str, label: &str, among: &[&str], choice: usize) -> PropRow {
    PropRow {
        kind: 23,
        ..choice_row(key, label, among, choice)
    }
}

pub fn square_row(key: &str, label: &str, among: &[&str; 9], choice: usize) -> PropRow {
    PropRow {
        kind: 24,
        ..choice_row(key, label, among, choice)
    }
}

pub fn button_row(key: &str, label: &str) -> PropRow {
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 6,
        ..PropRow::default()
    }
}

pub fn buttons_row(key: &str, labels: &[&str]) -> PropRow {
    PropRow {
        key: key.into(),
        kind: 13,
        choices: choices(labels),
        text: labels.join("\u{1f}").into(),
        ..PropRow::default()
    }
}

pub fn slider_row(key: &str, label: &str, value: i32, range: (i32, i32)) -> PropRow {
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 12,
        number: value,
        scale: 1,
        minimum: range.0,
        maximum: range.1,
        ..PropRow::default()
    }
}

pub fn note_row(text: &str) -> PropRow {
    PropRow {
        label: text.into(),
        kind: 7,
        ..PropRow::default()
    }
}

pub const SECOND_LINE: char = '\u{1e}';

pub fn picker_row(key: &str, label: &str, among: &[&str], choice: usize) -> PropRow {
    let (words, details): (Vec<&str>, Vec<&str>) = among
        .iter()
        .map(|choice| choice.split_once(SECOND_LINE).unwrap_or((choice, "")))
        .unzip();
    let mut row = PropRow {
        kind: 8,
        ..choice_row(key, label, &words, choice)
    };
    if details.iter().any(|detail| !detail.is_empty()) {
        row.details = choices(&details);
        row.text = among.join("\u{1f}").into();
    }
    row
}

pub fn value_row(key: &str, label: &str, name: &str) -> PropRow {
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 9,
        text: name.into(),
        ..PropRow::default()
    }
}

pub fn linked_row(key: &str, label: &str, source: (String, bool), remove: &str) -> PropRow {
    let (path, missing) = source;
    PropRow {
        kind: 22,
        on: missing,
        choices: choices(&[remove]),
        ..value_row(key, label, &path)
    }
}

pub fn long_text_row(key: &str, label: &str, text: &str) -> PropRow {
    PropRow {
        kind: 10,
        ..text_row(key, label, text)
    }
}

const ICONS_ACROSS: usize = 6;

/// The cells of the icon panel. The first takes the icon away, each group
/// starts a row, and `None` fills up the last row of a group.
fn icon_cells() -> Vec<Option<&'static str>> {
    let mut cells = vec![Some("")];
    for group in icons::GROUPS {
        cells.extend(group.iter().copied().map(Some));
        cells.resize(cells.len().next_multiple_of(ICONS_ACROSS), None);
    }
    cells
}

pub fn icon_panel() -> (Vec<SharedString>, Vec<i32>) {
    let cells = icon_cells();
    let outlines = cells.iter().map(|name| match name {
        None | Some("") => SharedString::new(),
        Some(name) => icons::commands(name).into(),
    });
    let mut row = 0;
    let mut lines = Vec::new();
    for (index, group) in icons::GROUPS.iter().enumerate() {
        if index > 0 {
            lines.push(row as i32);
        }
        row += (group.len() + usize::from(index == 0)).div_ceil(ICONS_ACROSS);
    }
    (outlines.collect(), lines)
}

/// For each cell the nearest one with an icon at or before it, and at or after it.
pub fn icon_steps(cells: &[SharedString]) -> (Vec<i32>, Vec<i32>) {
    let filled = |place: &usize| *place == 0 || !cells[*place].is_empty();
    let near = |found: Option<usize>, place: usize| found.unwrap_or(place) as i32;
    (0..cells.len())
        .map(|place| {
            (
                near((0..=place).rev().find(filled), place),
                near((place..cells.len()).find(filled), place),
            )
        })
        .unzip()
}

pub fn icon_row(key: &str, label: &str, name: &str) -> PropRow {
    let place = icon_cells().iter().position(|known| *known == Some(name));
    let text = if name.is_empty() {
        ""
    } else {
        icons::commands(name)
    };
    PropRow {
        key: key.into(),
        label: label.into(),
        kind: 11,
        choice: place.map_or(-1, |place| place as i32),
        text: text.into(),
        ..PropRow::default()
    }
}

pub fn icon_chosen(text: &str) -> Option<String> {
    let place = text.trim().parse::<usize>().ok()?;
    icon_cells().get(place)?.map(str::to_string)
}

pub fn same(a: &PropRow, b: &PropRow) -> bool {
    a.key == b.key
        && a.label == b.label
        && a.kind == b.kind
        && a.number == b.number
        && a.scale == b.scale
        && a.decimals == b.decimals
        && a.minimum == b.minimum
        && a.maximum == b.maximum
        && a.refuse == b.refuse
        && a.text == b.text
        && a.on == b.on
        && a.colour == b.colour
        && a.choice == b.choice
        && a.help == b.help
}

pub fn sync_props(model: &VecModel<PropRow>, rows: Vec<PropRow>) {
    sync_rows(model, rows, same);
}

pub fn sync_rows<T: Clone + 'static>(
    model: &VecModel<T>,
    rows: Vec<T>,
    same: impl Fn(&T, &T) -> bool,
) {
    if model.row_count() != rows.len() {
        model.set_vec(rows);
        return;
    }
    for (index, row) in rows.into_iter().enumerate() {
        if model.row_data(index).is_none_or(|old| !same(&old, &row)) {
            model.set_row_data(index, row);
        }
    }
}

pub fn splice_props(model: &VecModel<PropRow>, rows: Vec<PropRow>) {
    let alike = |place: usize, row: &PropRow| {
        model
            .row_data(place)
            .is_some_and(|old| old.key == row.key && old.kind == row.kind)
    };
    let (old, new) = (model.row_count(), rows.len());
    if old != new {
        let most = old.min(new);
        let head = (0..most)
            .take_while(|&place| alike(place, &rows[place]))
            .count();
        let tail = (1..=most - head)
            .take_while(|&back| alike(old - back, &rows[new - back]))
            .count();
        for place in (head..old - tail).rev() {
            model.remove(place);
        }
        for (place, row) in rows.iter().enumerate().take(new - tail).skip(head) {
            model.insert(place, row.clone());
        }
    }
    sync_props(model, rows);
}
