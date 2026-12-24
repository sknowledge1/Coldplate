use std::collections::BTreeMap;

use serde_json::Value;

use crate::families::{self, NAME, name_slots};
use crate::record::Recording;

pub(crate) fn is_reading(text: &str) -> bool {
    let figure = text
        .trim_start_matches(|c: char| c.is_whitespace() || c == '+' || c == '-')
        .starts_with(|c: char| c.is_numeric());
    let mut chars = text.chars();
    let sign = match (chars.next(), chars.next()) {
        (Some(c), None) => !(c.is_alphanumeric() || c == '_' || c == '#'),
        (None, _) => true,
        _ => false,
    };
    figure || sign || text.chars().all(|c| "-–:. ".contains(c))
}

pub(super) fn names(recordings: &[Recording], own: &Recording) -> BTreeMap<String, String> {
    let others = recordings.iter().filter(|other| other.place != own.place);
    let every: Vec<_> = [own].into_iter().chain(others).collect();
    let mut found = BTreeMap::new();
    for recording in &every {
        let report = families::of(recording).names.and_then(|names| {
            let name = format!("feature-{:02x}.bin", names.report);
            recording.files.get(&name)
        });
        let Some((report, slots)) = report.and_then(|r| Some((r, name_slots(r.len())?))) else {
            continue;
        };
        for slot in 0..slots.count {
            let at = slots.first + slot * NAME;
            let raw = report[at..at + NAME].split(|&b| b == 0).next();
            let raw = raw.unwrap_or_default();
            let text = std::str::from_utf8(raw).map_or_else(
                |_| raw.iter().map(|&b| char::from(b)).collect(),
                ToOwned::to_owned,
            );
            if !text.is_empty() {
                let neutral = format!("Name{}", slot + 1);
                found.entry(text).or_insert(neutral);
            }
        }
    }
    let mut next = 0;
    let pages = every
        .iter()
        .filter_map(|recording| recording.pages.as_ref());
    for text in pages.flat_map(|pages| typed(pages)) {
        if !text.is_empty() && !found.contains_key(text) {
            next += 1;
            found.insert(text.to_owned(), format!("Text{next}"));
        }
    }
    found
}

fn typed(pages: &[Value]) -> Vec<&str> {
    let sections: Vec<_> = pages.iter().filter(|line| line[0] == "section").collect();
    pages
        .iter()
        .filter_map(|line| {
            if let Some(of) = line.get("of") {
                return of.as_str();
            }
            let value = &line[6]["value"];
            match line[0].as_str()? {
                "text" => value
                    .as_str()
                    .filter(|text| line[1] != "#" && text.parse::<f64>().is_err()),
                "item" if value.is_boolean() => line[1].as_str(),
                "radio" if sections.iter().any(|section| section[1] == line[1]) => line[1].as_str(),
                _ => None,
            }
        })
        .collect()
}

fn swap(text: &str, name: &str, neutral: &str) -> String {
    let edge = |c: Option<char>| c.is_none_or(|c| "/.".contains(c));
    let mut found = String::new();
    let mut from = 0;
    for (at, _) in text.match_indices(name) {
        let end = at + name.len();
        if edge(text[..at].chars().next_back()) && edge(text[end..].chars().next()) {
            found.push_str(&text[from..at]);
            found.push_str(neutral);
            from = end;
        }
    }
    found + &text[from..]
}

pub(super) fn public(
    pages: &[Value],
    names: &BTreeMap<String, String>,
    private: impl Fn(&str) -> bool,
) -> Vec<Value> {
    let icons = pages.iter().filter(|line| line[0] == "icon");
    let sources: Vec<_> = icons
        .filter_map(|line| line[1].as_str())
        .filter(|label| label.contains('/'))
        .collect();
    let is_path = |text: &str| {
        text.matches('/').count() > 1 || sources.iter().any(|source| text.starts_with(source))
    };
    let mut longest: Vec<_> = names.iter().collect();
    longest.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let clean = |text: &str| -> String {
        if let Some(neutral) = names.get(text) {
            return neutral.clone();
        }
        if private(text) {
            return "…".into();
        }
        let short = match text.split_once('/') {
            Some((first, _)) if is_path(text) && !is_reading(text) => format!("{first}/…"),
            _ => text.to_owned(),
        };
        longest
            .iter()
            .fold(short, |text, (name, neutral)| swap(&text, name, neutral))
    };
    pages
        .iter()
        .cloned()
        .map(|mut line| {
            if let Some(Value::String(of)) = line.get_mut("of") {
                *of = clean(of);
            } else if let Value::Array(line) = &mut line {
                if let Some(Value::String(label)) = line.get_mut(1) {
                    *label = clean(label);
                }
                if let Some(Value::String(value)) =
                    line.get_mut(6).and_then(|extra| extra.get_mut("value"))
                {
                    *value = clean(value);
                }
            }
            line
        })
        .collect()
}
