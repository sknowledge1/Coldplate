use coldplate_ipc::i18n::{tr_later, tr_static};
use coldplate_ipc::{AutoRule, Compare, RuleCondition, WhenNone};
use slint::ComponentHandle;

use super::super::Controller;
use super::super::play::Pick;
use super::super::props::choice_row;
use crate::{Play, PropRow};

pub(super) fn inner(label: &str) -> String {
    format!("    {label}")
}

const DAYS: [&str; 7] = [
    // i18n: the days of the week, shortened. They are read as well when someone writes them, so none may be part of another.
    tr_later("Mon"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Tue"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Wed"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Thu"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Fri"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Sat"),
    // i18n: a day of the week, shortened, like "Mon"
    tr_later("Sun"),
];

fn seconds_of(text: &str) -> Option<u32> {
    let parts: Vec<&str> = text.trim().split(':').map(str::trim).collect();
    if parts.len() > 3 {
        return None;
    }
    let numbers: Vec<u32> = parts
        .iter()
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let at = |place: usize| numbers.get(place).copied().unwrap_or(0);
    let (hours, minutes, seconds) = (at(0), at(1), at(2));
    if hours < 24 && minutes < 60 && seconds < 60 {
        Some(hours * 3600 + minutes * 60 + seconds)
    } else {
        (hours == 24 && minutes == 0 && seconds == 0).then_some(RuleCondition::DAY)
    }
}

pub(super) fn presets_row(key: &str, presets: &[u32], seconds: u32) -> PropRow {
    let texts: Vec<String> = presets
        .iter()
        .map(|preset| coldplate_ipc::play::duration_text(u64::from(*preset)))
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    PropRow {
        choice: presets
            .iter()
            .position(|preset| *preset == seconds)
            .map_or(-1, |place| place as i32),
        ..choice_row(key, "", &texts, 0)
    }
}

pub(super) fn clock_text(seconds: u32) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

pub(super) fn days_text(days: u8) -> String {
    DAYS.iter()
        .enumerate()
        .filter(|(index, _)| days & (1 << index) != 0)
        .map(|(_, day)| tr_static(day))
        .collect::<Vec<_>>()
        .join(" ")
}

fn days_of(text: &str) -> u8 {
    let lower = text.to_lowercase();
    if lower.contains("daily") || lower.contains("every") {
        return 0b111_1111;
    }
    let mut days = 0;
    if lower.contains("weekday") {
        days |= 0b001_1111;
    }
    if lower.contains("weekend") {
        days |= 0b110_0000;
    }
    let named = |names: [&str; 7]| {
        names
            .iter()
            .enumerate()
            .filter(|(_, day)| lower.contains(&day.to_lowercase()))
            .fold(0, |days, (index, _)| days | 1 << index)
    };
    let shown = named(DAYS.map(tr_static));
    days | if shown == 0 { named(DAYS) } else { shown }
}

impl Controller {
    pub(in crate::controller) fn set_rule_setting(&mut self, key: &str, text: &str) {
        let number = text.trim().parse::<f64>().ok();
        let choice = text.trim().parse::<usize>().ok();
        let profile_count = self.play.profiles.profiles.len();
        let rules = &mut self.play.profiles.rules;
        if key == "automatic" {
            self.play.profiles.automatic = text == "1";
            self.send_profiles();
            return;
        }
        if key == "when-none" {
            self.play.profiles.when_none = if choice == Some(1) {
                WhenNone::Keep
            } else {
                WhenNone::Default
            };
            self.send_profiles();
            return;
        }
        if key == "rule-add" {
            rules.push(AutoRule {
                profile: 1,
                conditions: vec![RuleCondition::Process {
                    name: String::new(),
                    need: coldplate_ipc::ProcessNeed::One,
                }],
            });
            self.send_profiles();
            return;
        }
        let Some((index, rest)) = key
            .strip_prefix("rule")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, rest)| Some((index.parse::<usize>().ok()?, rest)))
        else {
            return;
        };
        if index >= rules.len() {
            return;
        }
        let mut unread = false;
        match rest {
            "profile" => {
                rules[index].profile = choice.map_or(rules[index].profile, |choice| {
                    (choice + 1).clamp(1, profile_count) as u8
                })
            }
            "add" => rules[index].conditions.push(RuleCondition::Process {
                name: String::new(),
                need: coldplate_ipc::ProcessNeed::One,
            }),
            "up" => {
                if index > 0 {
                    rules.swap(index, index - 1);
                }
            }
            "remove" => {
                rules.remove(index);
            }
            _ => {
                let Some((position, what)) = rest
                    .strip_prefix("cond")
                    .and_then(|rest| rest.split_once('-'))
                    .and_then(|(position, what)| Some((position.parse::<usize>().ok()?, what)))
                else {
                    return;
                };
                let conditions = &mut rules[index].conditions;
                if position >= conditions.len() {
                    return;
                }
                if what == "remove" {
                    conditions.remove(position);
                } else if what == "value" {
                    self.play.picking = Some(Pick::Condition(index, position));
                    if let Some(window) = self.window.upgrade() {
                        window.global::<Play>().set_picking(true);
                    }
                    return;
                } else if what == "kind" {
                    let same = matches!(
                        (&conditions[position], choice),
                        (RuleCondition::Compare { .. }, Some(0))
                            | (RuleCondition::Process { .. }, Some(1))
                            | (RuleCondition::Time { .. }, Some(2))
                            | (RuleCondition::Interval { .. }, Some(3))
                    );
                    if !same {
                        conditions[position] = match choice {
                            Some(0) => RuleCondition::Compare {
                                value: String::new(),
                                test: Compare::Greater,
                                than: 0.0,
                                to: 0.0,
                                delay: 0,
                                band: 0.0,
                                release: 0,
                            },
                            Some(2) => RuleCondition::Time {
                                from: 0,
                                to: 0,
                                days: 0b111_1111,
                            },
                            Some(3) => RuleCondition::Interval {
                                total: 60,
                                start: 0,
                                active: 30,
                            },
                            _ => RuleCondition::Process {
                                name: String::new(),
                                need: coldplate_ipc::ProcessNeed::One,
                            },
                        };
                    }
                } else {
                    match (&mut conditions[position], what) {
                        (RuleCondition::Compare { test, .. }, "test") => {
                            *test = choice
                                .and_then(|choice| Compare::ALL.get(choice).copied())
                                .unwrap_or(*test);
                        }
                        (RuleCondition::Compare { than, .. }, "than") => {
                            *than = number.map_or(*than, |v| v / 100.0)
                        }
                        (RuleCondition::Compare { to, .. }, "to") => {
                            *to = number.map_or(*to, |v| v / 100.0)
                        }
                        (RuleCondition::Compare { delay, .. }, "delay") => {
                            *delay = number
                                .map_or(*delay, |seconds| seconds.clamp(0.0, 86_400.0) as u32);
                        }
                        (RuleCondition::Compare { band, .. }, "band") => {
                            *band = number.map_or(*band, |v| (v / 100.0).clamp(0.0, 1.0e6));
                        }
                        (RuleCondition::Compare { release, .. }, "release") => {
                            *release = number
                                .map_or(*release, |seconds| seconds.clamp(0.0, 86_400.0) as u32);
                        }
                        (RuleCondition::Process { name, .. }, "name") => {
                            *name = text.trim().chars().take(200).collect()
                        }
                        (RuleCondition::Process { need, .. }, "need") => {
                            *need = choice
                                .and_then(|choice| {
                                    coldplate_ipc::ProcessNeed::ALL.get(choice).copied()
                                })
                                .unwrap_or(*need);
                        }
                        (RuleCondition::Time { from, .. }, "from") => {
                            match seconds_of(text).filter(|seconds| *seconds < RuleCondition::DAY) {
                                Some(seconds) => *from = seconds,
                                None => unread = true,
                            }
                        }
                        (RuleCondition::Time { to, .. }, "to") => match seconds_of(text) {
                            Some(seconds) => *to = seconds,
                            None => unread = true,
                        },
                        (
                            RuleCondition::Interval {
                                total,
                                start,
                                active,
                            },
                            what,
                        ) if what.starts_with("total")
                            || what.starts_with("start")
                            || what.starts_with("active") =>
                        {
                            let (seconds, presets) = match what.split('-').next() {
                                Some("total") => (total, &RuleCondition::INTERVAL_TOTALS[..]),
                                Some("start") => (start, &RuleCondition::INTERVAL_STARTS[..]),
                                _ => (active, &RuleCondition::INTERVAL_ACTIVES[..]),
                            };
                            let chosen = if what.ends_with("-preset") {
                                choice.and_then(|choice| presets.get(choice).copied())
                            } else {
                                coldplate_ipc::play::duration_of(text)
                                    .and_then(|typed| u32::try_from(typed).ok())
                            };
                            match chosen {
                                Some(chosen) => {
                                    *seconds = chosen.min(RuleCondition::LONGEST_INTERVAL)
                                }
                                None => unread = true,
                            }
                        }
                        (RuleCondition::Time { days, .. }, "days") => {
                            let read = days_of(text);
                            if read != 0 {
                                *days = read;
                            }
                        }
                        _ => return,
                    }
                }
            }
        }
        if unread {
            self.refresh_profiles_page();
            return;
        }
        self.send_profiles();
    }

    pub(in crate::controller) fn condition_value_picked(
        &mut self,
        rule: usize,
        condition: usize,
        value: &str,
    ) {
        if let Some(RuleCondition::Compare { value: watched, .. }) = self
            .play
            .profiles
            .rules
            .get_mut(rule)
            .and_then(|rule| rule.conditions.get_mut(condition))
        {
            *watched = value.to_string();
            self.send_profiles();
        }
    }
}
