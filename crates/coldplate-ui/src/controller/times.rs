use coldplate_ipc::play::{duration_of, duration_text};

use super::Controller;
use super::props::choice_row;
use crate::PropRow;
use crate::i18n::{tr, tr_static, trf};

const DAY: u64 = 86_400;
const MONTH: u64 = 30 * DAY;

pub(super) const RUN_AFTER: [u32; 6] = [0, 5, 10, 30, 60, 300];
pub(super) const RUN_LIMIT: [u32; 9] = [0, 10, 30, 60, 300, 600, 1800, 3600, 14_400];
pub(super) const RUN_AGAIN: [u32; 9] = [5, 15, 30, 60, 600, 1800, 3600, 14_400, 28_800];

fn short(seconds: u64) -> String {
    match seconds / DAY {
        // i18n: a button with a time, kept very short: one month
        30 if seconds.is_multiple_of(DAY) => tr("1M"),
        // i18n: a button with a time, kept very short: six months
        182 if seconds.is_multiple_of(DAY) => tr("6M"),
        // i18n: a button with a time, kept very short: one year
        365 if seconds.is_multiple_of(DAY) => tr("1Y"),
        _ => duration_text(seconds),
    }
}

pub(super) fn unnamed(presets: &[u32]) -> Vec<(u64, &'static str)> {
    presets
        .iter()
        .map(|seconds| (u64::from(*seconds), ""))
        .collect()
}

pub(super) fn time_row(
    key: &str,
    label: &str,
    seconds: u64,
    presets: &[(u64, &'static str)],
) -> PropRow {
    let texts: Vec<String> = presets.iter().map(|(preset, _)| short(*preset)).collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let names: Vec<&str> = presets
        .iter()
        .zip(&texts)
        .map(|((_, name), text)| {
            if name.is_empty() {
                *text
            } else {
                tr_static(name)
            }
        })
        .collect();
    PropRow {
        kind: 14,
        choice: presets
            .iter()
            .position(|(preset, _)| *preset == seconds)
            .map_or(-1, |place| place as i32),
        details: choice_row("", "", &names, 0).choices,
        text: duration_text(seconds).into(),
        ..choice_row(key, label, &texts, 0)
    }
}

fn chosen(text: &str, presets: &[(u64, &'static str)]) -> Option<u64> {
    match text.strip_prefix('#') {
        Some(place) => presets
            .get(place.parse::<usize>().ok()?)
            .map(|(seconds, _)| *seconds),
        None => typed(text, presets),
    }
}

fn typed(text: &str, presets: &[(u64, &'static str)]) -> Option<u64> {
    let text = text.trim();
    let shown = presets.iter().find(|(seconds, _)| {
        let label = short(*seconds);
        label == text || (!text.ends_with('m') && label.eq_ignore_ascii_case(text))
    });
    if let Some((seconds, _)) = shown {
        return Some(*seconds);
    }
    let months = presets.iter().any(|(seconds, _)| *seconds == MONTH);
    duration_of(text).filter(|_| !(months && text.contains('M')))
}

impl Controller {
    pub(super) fn time_set(
        &mut self,
        text: &str,
        presets: &[(u64, &'static str)],
        (shortest, longest): (u64, u64),
    ) -> Option<u64> {
        let Some(seconds) = chosen(text, presets) else {
            self.problem(&tr(
                "This time cannot be read, so the old one stays. Write it with units, such as 1h 30m, or in seconds.",
            ));
            return None;
        };
        if !(shortest..=longest).contains(&seconds) {
            // i18n: both are spans of time with their units ("1s", "1h"): the shortest and the longest
            self.problem(&trf(
                "This time can be {0} to {1}, so the old one stays.",
                &[&duration_text(shortest), &duration_text(longest)],
            ));
            return None;
        }
        Some(seconds)
    }
}
