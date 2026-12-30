use std::collections::HashSet;
use std::rc::Rc;

use coldplate_ipc::i18n::{tr, tr_static, trf};
use coldplate_ipc::{AutoRule, Compare, GlobalProfile, ProcessNeed, RuleCondition, WhenNone};
use slint::{Model, ModelRc, VecModel};

use super::super::play::{outline, rgb};
use super::super::props::{
    add_row, clock_row, days_row, note_row, number_row, picker_row, read_row, source_row,
    splice_props,
};
use super::super::times::{time_row, unnamed};
use super::super::{Controller, sync};
use crate::{ConditionCard, PropRow, RuleCard};

const MOST_LETTERS: usize = 200;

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

fn compare_name(test: Compare) -> &'static str {
    match test {
        // i18n: how a rule compares a value with a number
        Compare::Less => tr_static("less than"),
        // i18n: how a rule compares a value with a number
        Compare::LessOrEqual => tr_static("less than or equal to"),
        // i18n: how a rule compares a value with a number
        Compare::Equal => tr_static("equal to"),
        // i18n: how a rule compares a value with a number
        Compare::GreaterOrEqual => tr_static("greater than or equal to"),
        // i18n: how a rule compares a value with a number
        Compare::Greater => tr_static("greater than"),
        // i18n: how a rule compares a value with a number
        Compare::NotEqual => tr_static("not equal to"),
        Compare::Range => tr_static("in the range of"),
    }
}

fn programs(name: &str) -> impl Iterator<Item = &str> {
    name.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn kind_of(condition: &RuleCondition) -> i32 {
    match condition {
        RuleCondition::Compare { .. } => 0,
        RuleCondition::Process { .. } => 1,
        RuleCondition::Time { .. } => 2,
        RuleCondition::Interval { .. } => 3,
    }
}

fn new_condition(kind: usize) -> Option<RuleCondition> {
    Some(match kind {
        0 => RuleCondition::Compare {
            value: String::new(),
            test: Compare::Less,
            than: 0.0,
            to: 0.0,
            delay: 0,
            band: 0.0,
            release: 0,
        },
        1 => RuleCondition::Process {
            name: String::new(),
            need: ProcessNeed::One,
        },
        2 => RuleCondition::Time {
            from: 0,
            to: 0,
            days: 0b111_1111,
        },
        3 => RuleCondition::Interval {
            total: 60,
            start: 0,
            active: 5,
        },
        _ => return None,
    })
}

fn program_rows(
    rows: &mut Vec<PropRow>,
    key: impl Fn(&str) -> String,
    name: &str,
    need: ProcessNeed,
) {
    rows.push(add_row(
        &key("program"),
        &tr("Programs"),
        &tr("Choose a Program"),
        "program",
    ));
    for (place, program) in programs(name).enumerate() {
        rows.push(source_row(
            &key(&format!("program{place}")),
            program,
            "",
            false,
            true,
        ));
    }
    let needs = ProcessNeed::ALL;
    rows.push(picker_row(
        &key("need"),
        // i18n: the label of how many of the programs have to run: one, all or none
        &tr("Holds when"),
        &needs.map(ProcessNeed::name),
        needs.iter().position(|each| *each == need).unwrap_or(0),
    ));
    if coldplate_ipc::sandbox::host_closed() {
        rows.push(note_row(&tr(
            "This Flatpak may not look outside its sandbox, so the rule sees only \
             Coldplate's own programs.",
        )));
    }
}

fn time_rows(
    rows: &mut Vec<PropRow>,
    key: impl Fn(&str) -> String,
    (from, to, days): (u32, u32, u8),
) {
    // i18n: the label of the time of day from which a condition holds
    let label = tr("From");
    rows.push(clock_row(&key("from"), &label, from));
    // i18n: the label of the time of day until which a condition holds
    let label = tr("To");
    rows.push(clock_row(&key("to"), &label, to));
    rows.push(days_row(
        &key("days"),
        // i18n: above seven switches, one for each day of the week on which a condition can hold
        &tr("Active on these days"),
        &[
            tr_static("Monday"),
            tr_static("Tuesday"),
            tr_static("Wednesday"),
            tr_static("Thursday"),
            tr_static("Friday"),
            tr_static("Saturday"),
            tr_static("Sunday"),
        ],
        days,
    ));
    rows.push(note_row(&tr(
        "Times are written as hours, minutes and seconds, such as 22:30:00. The condition \
         holds from the first time up to the second; one that ends before it starts runs \
         over midnight, one that ends where it starts holds all day. The day that counts \
         is the one it is now, also after midnight.",
    )));
}

fn interval_rows(rows: &mut Vec<PropRow>, key: impl Fn(&str) -> String, times: [u32; 3]) {
    let [total, start, active] = times;
    let times = [
        (
            "total",
            // i18n: the length of one round of an interval condition
            tr("Total time"),
            total,
            &RuleCondition::INTERVAL_TOTALS[..],
        ),
        (
            "start",
            // i18n: how far into each round an interval condition starts to hold
            tr("Starts after"),
            start,
            &RuleCondition::INTERVAL_STARTS[..],
        ),
        (
            "active",
            // i18n: for how long an interval condition holds in each round
            tr("Holds for"),
            active,
            &RuleCondition::INTERVAL_ACTIVES[..],
        ),
    ];
    for (what, label, seconds, presets) in times {
        rows.push(time_row(
            &key(what),
            &label,
            u64::from(seconds),
            &unnamed(presets),
        ));
    }
    rows.push(note_row(&tr(
        "In every round the condition holds from the start for the time given, at most \
         until the round ends; then the next round begins. The rounds count from when the \
         global profiles were last changed or the service started. Times are written \
         in d, h, m and s, such as 1h 30m.",
    )));
}

fn condition_card(kind: i32, rows: &Rc<VecModel<PropRow>>) -> ConditionCard {
    let is_source = |row: &PropRow| matches!(row.kind, 16 | 19);
    ConditionCard {
        kind,
        sources: rows.iter().take_while(is_source).count() as i32,
        notes: rows.iter().filter(|row| row.kind == 7).count() as i32,
        rows: ModelRc::from(rows.clone()),
    }
}

impl Controller {
    fn compare_rows(
        &self,
        rows: &mut Vec<PropRow>,
        key: impl Fn(&str) -> String,
        condition: &RuleCondition,
    ) {
        let RuleCondition::Compare {
            value,
            test,
            than,
            to,
            delay,
            band,
            release,
        } = condition
        else {
            return;
        };
        rows.push(add_row(
            &key("value"),
            &tr("Data source"),
            &tr("Choose a Data Source"),
            "source",
        ));
        if !value.is_empty() {
            let known = self.info(value);
            let place = known.map_or_else(
                || tr("This value is not there now"),
                |info| info.path.join(" / "),
            );
            let name =
                known.map_or_else(|| self.block_source_name(value), |info| info.name.clone());
            rows.push(read_row(
                &key("source"),
                &name,
                &place,
                self.rule_reading(value),
            ));
        }
        rows.push(picker_row(
            &key("test"),
            // i18n: the label of how a value is compared: greater, less, equal
            &tr("Condition"),
            &Compare::ALL.map(compare_name),
            Compare::ALL
                .iter()
                .position(|known| known == test)
                .unwrap_or(0),
        ));
        let limit = |what: &str, label: String, number: f64| {
            number_row(&key(what), &label, number, 100, 2, (-1.0e6, 1.0e6))
        };
        if *test == Compare::Range {
            rows.push(limit("than", tr("From"), *than));
            rows.push(limit("to", tr("To"), *to));
        } else {
            // i18n: the number a rule compares a value with
            rows.push(limit("than", tr("Limit"), *than));
        }
        let seconds = |what: &str, label: String, number: u32| {
            number_row(&key(what), &label, f64::from(number), 1, 0, (0.0, 86_400.0))
        };
        // i18n: for how many seconds a comparison has to hold before it counts
        rows.push(seconds("delay", tr("Delay in s"), *delay));
        if test.has_band() {
            // i18n: how far back past its limit a comparison that counts may go and still count
            let label = tr("Hysteresis");
            rows.push(number_row(
                &key("band"),
                &label,
                *band,
                100,
                2,
                (0.0, 1.0e6),
            ));
        }
        // i18n: for how many seconds a comparison still counts after it stopped holding
        rows.push(seconds("release", tr("Release delay in s"), *release));
        rows.push(note_row(if test.has_band() {
            tr_static(
                "The delay holds the comparison back until it has held that long. Once it \
                 counts, it keeps counting while the value stays within the hysteresis past \
                 the limit, and for the release delay after that.",
            )
        } else {
            tr_static(
                "The delay holds the comparison back until it has held that long. Once it \
                 counts, it keeps counting for the release delay after it stops holding.",
            )
        }));
    }

    fn rule_reading(&self, value: &str) -> Option<String> {
        self.info(value)
            .map(|info| self.value_text(info, self.reading(value)))
    }

    pub(in crate::controller) fn refresh_rule_readings(&self) {
        let conditions = self.play.profiles.rules.iter();
        let conditions = conditions.flat_map(|rule| &rule.conditions);
        for (condition, rows) in conditions.zip(self.play.condition_rows.iter().flatten()) {
            let RuleCondition::Compare { value, .. } = condition else {
                continue;
            };
            let Some((place, mut row)) = rows.iter().enumerate().find(|(_, row)| row.kind == 16)
            else {
                continue;
            };
            let reading = self.rule_reading(value).unwrap_or_default();
            if row.help != reading.as_str() {
                row.help = reading.into();
                rows.set_row_data(place, row);
            }
        }
    }

    pub(super) fn show_rules(&mut self) {
        let mut rows = Vec::new();
        for (index, rule) in self.play.profiles.rules.iter().enumerate() {
            let conditions = rule.conditions.iter().enumerate();
            rows.push(
                conditions
                    .map(|(position, condition)| {
                        let key = |what: &str| format!("rule{index}-cond{position}-{what}");
                        let mut rows = Vec::new();
                        match condition {
                            RuleCondition::Compare { .. } => {
                                self.compare_rows(&mut rows, key, condition);
                            }
                            RuleCondition::Process { name, need } => {
                                program_rows(&mut rows, key, name, *need);
                            }
                            RuleCondition::Time { from, to, days } => {
                                time_rows(&mut rows, key, (*from, *to, *days));
                            }
                            RuleCondition::Interval {
                                total,
                                start,
                                active,
                            } => interval_rows(&mut rows, key, [*total, *start, *active]),
                        }
                        (kind_of(condition), rows)
                    })
                    .collect::<Vec<_>>(),
            );
        }
        // An explanation stands once, with the first condition it fits, to keep the rules short.
        let mut told = HashSet::new();
        for (_, rows) in rows.iter_mut().flatten() {
            rows.retain(|row| row.kind != 7 || told.insert(row.label.clone()));
        }
        let shown = &self.play.rule_cards;
        let same = shown.row_count() == rows.len()
            && shown.iter().zip(&rows).all(|(card, rows)| {
                card.conditions.row_count() == rows.len()
                    && card
                        .conditions
                        .iter()
                        .zip(rows)
                        .all(|(card, (kind, _))| card.kind == *kind)
            });
        let mut conditions = Vec::new();
        if same {
            conditions.extend(shown.iter().map(|card| card.conditions));
            let models = self.play.condition_rows.iter().flatten();
            for (model, (_, rows)) in models.zip(rows.into_iter().flatten()) {
                splice_props(model, rows);
            }
            for (cards, models) in conditions.iter().zip(&self.play.condition_rows) {
                for (place, model) in models.iter().enumerate() {
                    if let Some(card) = cards.row_data(place) {
                        cards.set_row_data(place, condition_card(card.kind, model));
                    }
                }
            }
        } else {
            self.play.condition_rows.clear();
            for rows in rows {
                let (kinds, models): (Vec<i32>, Vec<_>) = rows
                    .into_iter()
                    .map(|(kind, rows)| (kind, Rc::new(VecModel::from(rows))))
                    .unzip();
                let cards = kinds.into_iter().zip(&models);
                let cards = cards.map(|(kind, rows)| condition_card(kind, rows));
                conditions.push(ModelRc::from(Rc::new(VecModel::from_iter(cards))));
                self.play.condition_rows.push(models);
            }
        }
        let profiles = &self.play.profiles;
        let fallback = GlobalProfile::default();
        let cards = profiles.rules.iter().zip(conditions).enumerate();
        let cards = cards
            .map(|(index, (rule, conditions))| {
                let place = usize::from(rule.profile).wrapping_sub(1);
                let known = profiles.profiles.get(place);
                let profile = known.unwrap_or(&fallback);
                let missing = || {
                    let name = trf("Global profile {0}", &[&rule.profile]);
                    // i18n: {0} says what a rule was set to do
                    trf("{0} (no longer there)", &[&name])
                };
                RuleCard {
                    profile: i32::from(rule.profile),
                    name: known
                        .map_or_else(missing, |known| known.name.clone())
                        .into(),
                    colour: rgb(profile.colour_at(place)),
                    icon: outline(&profile.icon).into(),
                    mark: match self.play.rules_met.get(index).copied().flatten() {
                        None => 0,
                        Some(true) => 1,
                        Some(false) => 2,
                    },
                    conditions,
                }
            })
            .collect();
        sync(&self.play.rule_cards, cards);
    }

    pub(in crate::controller) fn set_rule_setting(&mut self, key: &str, text: &str) {
        let number = text.trim().parse::<f64>().ok();
        let choice = text.trim().parse::<usize>().ok();
        let profile_count = self.play.profiles.profiles.len();
        let presets = match key.rsplit('-').next() {
            Some("total") => Some(&RuleCondition::INTERVAL_TOTALS[..]),
            Some("start") => Some(&RuleCondition::INTERVAL_STARTS[..]),
            Some("active") => Some(&RuleCondition::INTERVAL_ACTIVES[..]),
            _ => None,
        };
        let longest = u64::from(RuleCondition::LONGEST_INTERVAL);
        let time = presets
            .and_then(|presets| self.time_set(text, &unnamed(presets), (0, longest)))
            .map(|seconds| seconds as u32);
        if presets.is_some() && time.is_none() {
            return;
        }
        let rules = &mut self.play.profiles.rules;
        match key {
            "automatic" => {
                self.play.profiles.automatic = text == "1";
                return self.send_profiles();
            }
            "when-none" => {
                self.play.profiles.when_none = if choice == Some(1) {
                    WhenNone::Keep
                } else {
                    WhenNone::Default
                };
                return self.send_profiles();
            }
            "rule-new" => {
                let numbers = text.split_once(' ').and_then(|(profile, kind)| {
                    Some((profile.parse::<usize>().ok()?, kind.parse().ok()?))
                });
                let Some((profile, kind)) = numbers.filter(|(place, _)| *place < profile_count)
                else {
                    return;
                };
                let Some(condition) = new_condition(kind) else {
                    return;
                };
                rules.push(AutoRule {
                    profile: profile as u8 + 1,
                    conditions: vec![condition],
                });
                return self.send_profiles();
            }
            _ => {}
        }
        let Some((index, rest)) = key
            .strip_prefix("rule")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, rest)| Some((index.parse::<usize>().ok()?, rest)))
            .filter(|(index, _)| *index < rules.len())
        else {
            return;
        };
        match rest {
            "profile" => {
                let Some(profile) = choice.filter(|choice| *choice < profile_count) else {
                    return;
                };
                rules[index].profile = profile as u8 + 1;
            }
            "and" => {
                let Some(condition) = choice.and_then(new_condition) else {
                    return;
                };
                rules[index].conditions.push(condition);
            }
            "up" if index > 0 => rules.swap(index, index - 1),
            "down" if index + 1 < rules.len() => rules.swap(index, index + 1),
            "remove" => {
                rules.remove(index);
            }
            _ => {
                let Some((position, what)) = rest
                    .strip_prefix("cond")
                    .and_then(|rest| rest.split_once('-'))
                    .and_then(|(position, what)| Some((position.parse::<usize>().ok()?, what)))
                    .filter(|(position, _)| *position < rules[index].conditions.len())
                else {
                    return;
                };
                if what == "remove" {
                    rules[index].conditions.remove(position);
                    return self.send_profiles();
                }
                let condition = &mut rules[index].conditions[position];
                match change_condition(condition, what, text, number, time) {
                    Changed::Yes => {}
                    Changed::No => return self.refresh_profiles_page(),
                    Changed::Full => {
                        return self.problem(&tr("This condition has no room for more programs."));
                    }
                }
            }
        }
        self.send_profiles();
    }
}

enum Changed {
    Yes,
    No,
    Full,
}

fn change_condition(
    condition: &mut RuleCondition,
    what: &str,
    text: &str,
    number: Option<f64>,
    time: Option<u32>,
) -> Changed {
    let choice = text.trim().parse::<usize>().ok();
    let seconds = number.map(|seconds| seconds.clamp(0.0, 86_400.0) as u32);
    match (condition, what) {
        (RuleCondition::Compare { value, .. }, "value") => *value = text.to_string(),
        (RuleCondition::Compare { test, .. }, "test") => {
            let chosen = choice.and_then(|choice| Compare::ALL.get(choice));
            *test = chosen.copied().unwrap_or(*test);
        }
        (RuleCondition::Compare { than, .. }, "than") => {
            *than = number.map_or(*than, |v| v / 100.0);
        }
        (RuleCondition::Compare { to, .. }, "to") => *to = number.map_or(*to, |v| v / 100.0),
        (RuleCondition::Compare { delay, .. }, "delay") => *delay = seconds.unwrap_or(*delay),
        (RuleCondition::Compare { band, .. }, "band") => {
            *band = number.map_or(*band, |v| (v / 100.0).clamp(0.0, 1.0e6));
        }
        (RuleCondition::Compare { release, .. }, "release") => {
            *release = seconds.unwrap_or(*release);
        }
        (RuleCondition::Process { name, .. }, "program") => {
            let mut names: Vec<&str> = programs(name).collect();
            for program in programs(text) {
                if !names
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(program))
                {
                    names.push(program);
                }
            }
            let joined = names.join(", ");
            if joined.chars().count() > MOST_LETTERS.max(name.chars().count()) {
                return Changed::Full;
            }
            *name = joined;
        }
        (RuleCondition::Process { need, .. }, "need") => {
            let chosen = choice.and_then(|choice| ProcessNeed::ALL.get(choice));
            *need = chosen.copied().unwrap_or(*need);
        }
        (RuleCondition::Process { name, .. }, _) => {
            let place = what
                .strip_prefix("program")
                .and_then(|rest| rest.strip_suffix("-remove"))
                .and_then(|place| place.parse::<usize>().ok());
            let Some(place) = place else {
                return Changed::No;
            };
            let names = programs(name).enumerate();
            let left: Vec<&str> = names
                .filter(|(index, _)| *index != place)
                .map(|(_, program)| program)
                .collect();
            *name = left.join(", ");
        }
        (RuleCondition::Time { from, .. }, "from") => match seconds_of(text) {
            Some(seconds) if seconds < RuleCondition::DAY => *from = seconds,
            _ => return Changed::No,
        },
        (RuleCondition::Time { to, .. }, "to") => match seconds_of(text) {
            Some(seconds) => *to = seconds,
            None => return Changed::No,
        },
        (RuleCondition::Time { days, .. }, "days") => match choice {
            Some(day @ 0..7) => *days ^= 1 << day,
            _ => return Changed::No,
        },
        (RuleCondition::Interval { total, .. }, "total") => *total = time.unwrap_or(*total),
        (RuleCondition::Interval { start, .. }, "start") => *start = time.unwrap_or(*start),
        (RuleCondition::Interval { active, .. }, "active") => *active = time.unwrap_or(*active),
        _ => return Changed::No,
    }
    Changed::Yes
}
