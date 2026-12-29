use coldplate_ipc::play::{duration_of, duration_text};

use super::Controller;
use super::props::choice_row;
use crate::PropRow;
use crate::i18n::{tr, tr_static, trf};

const DAY: u64 = 86_400;

pub(super) const RUN_AFTER: [u32; 6] = [0, 5, 10, 30, 60, 300];
pub(super) const RUN_LIMIT: [u32; 9] = [0, 10, 30, 60, 300, 600, 1800, 3600, 14_400];
pub(super) const RUN_AGAIN: [u32; 9] = [5, 15, 30, 60, 600, 1800, 3600, 14_400, 28_800];

fn short(seconds: u64) -> String {
    match seconds / DAY {
        // i18n: a button with a time, kept very short: one month
        30 if seconds % DAY == 0 => tr("1M"),
        // i18n: a button with a time, kept very short: six months
        182 if seconds % DAY == 0 => tr("6M"),
        // i18n: a button with a time, kept very short: one year
        365 if seconds % DAY == 0 => tr("1Y"),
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
        None => duration_of(text),
    }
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
        let kept = seconds.clamp(shortest, longest);
        if kept != seconds {
            // i18n: all three are spans of time with their units ("1s", "1h"): the shortest, the longest, and the one used now
            self.problem(&trf(
                "This time can be {0} to {1}. It is now set to {2}.",
                &[
                    &duration_text(shortest),
                    &duration_text(longest),
                    &duration_text(kept),
                ],
            ));
        }
        Some(kept)
    }
}

#[cfg(test)]
mod tests {
    use slint::Model;

    use super::*;

    #[test]
    fn a_time_that_is_no_preset_is_shown_as_it_is_stored() {
        let presets = [(1, ""), (30 * DAY, "")];
        let row = time_row("keep", "", 30 * DAY, &presets);
        assert_eq!((row.choice, row.text.as_str()), (1, "30d"));
        assert_eq!(row.choices.row_data(1).unwrap(), "1M");
        let row = time_row("keep", "", 5400, &presets);
        assert_eq!((row.choice, row.text.as_str()), (-1, "1h 30m"));
    }

    #[test]
    fn a_preset_and_the_same_time_typed_store_the_same() {
        let presets = unnamed(&RUN_AGAIN);
        for (place, (seconds, _)) in presets.iter().enumerate() {
            assert_eq!(chosen(&format!("#{place}"), &presets), Some(*seconds));
            assert_eq!(chosen(&duration_text(*seconds), &presets), Some(*seconds));
        }
        assert_eq!(chosen("#9", &presets), None);
        assert_eq!(chosen("soon", &presets), None);
    }
}
