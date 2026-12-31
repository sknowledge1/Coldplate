use std::collections::{BTreeMap, HashSet};

use coldplate_ipc::graph::{Graph, Kind, Runner, World};
use coldplate_ipc::state::{RuleHold as Hold, RuleTimers};
use coldplate_ipc::{Action, GlobalProfiles, OutputAction, RuleCondition, VirtualSensor, WhenNone};

use crate::config::Automation;
use crate::session::SLEEP_GAP;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub seconds: u32,
    pub weekday: u8,
}

pub type BlockValues = Vec<Vec<Option<f32>>>;

const FIRST_READ_WAIT: u64 = 10;
const WAKE_GRACE: f64 = 3.0;

pub struct Due {
    pub run: Vec<(usize, f64)>,
    pub unread: Vec<(usize, String)>,
}

#[derive(Debug, Clone, Default)]
struct ActionState {
    high_since: Option<u64>,
    read_since: Option<u64>,
    ran_at: Option<u64>,
    last_run: Option<u64>,
    missed: bool,
    waiting: Option<String>,
}

fn runs(processes: &HashSet<String>, process: &str) -> bool {
    processes.contains(process)
        || processes
            .iter()
            .any(|name| name.eq_ignore_ascii_case(process))
}

struct Scope<'a> {
    read: &'a dyn Fn(&str) -> Option<f64>,
    processes: &'a HashSet<String>,
    stored: &'a mut BTreeMap<String, f64>,
    changed: &'a mut bool,
    owner: String,
    read_once: &'a HashSet<String>,
    unread_sensors: &'a HashSet<String>,
}

impl World for Scope<'_> {
    fn value(&self, id: &str) -> Option<f64> {
        (self.read)(id)
    }

    fn runs(&self, process: &str) -> bool {
        runs(self.processes, process)
    }

    fn stored(&self, block: u32) -> Option<f64> {
        self.stored.get(&format!("{}/{block}", self.owner)).copied()
    }

    fn store(&mut self, block: u32, value: f64) {
        self.stored.insert(format!("{}/{block}", self.owner), value);
        *self.changed = true;
    }

    fn unread(&self, id: &str) -> bool {
        self.unread_sensors.contains(id) || !self.read_once.contains(id)
    }
}

fn note_read(read_once: &mut HashSet<String>, graph: &Graph, read: &dyn Fn(&str) -> Option<f64>) {
    for id in graph.sources() {
        if !read_once.contains(id) && read(id).is_some_and(f64::is_finite) {
            read_once.insert(id.to_string());
        }
    }
}

fn alerts(action: &Action) -> bool {
    matches!(
        action,
        Action::Sound { .. }
            | Action::Popup { .. }
            | Action::Notification { .. }
            | Action::Log { .. }
            | Action::Journal { .. }
            | Action::Email { .. }
            | Action::Mqtt { .. }
            | Action::Computer { .. }
    )
}

pub struct Runtime {
    sensors: Vec<Runner>,
    actions: Vec<Runner>,
    action_states: Vec<ActionState>,
    action_values: Vec<Option<f64>>,
    rule_holds: Vec<Vec<Hold>>,
    rounds_from: Option<u64>,
    rules_from: Option<u64>,
    resumed: bool,
    seen: Option<u64>,
    read_once: HashSet<String>,
    unread_sensors: HashSet<String>,
}

impl Runtime {
    pub fn new(play: &Automation) -> Self {
        Self {
            sensors: play
                .sensors
                .iter()
                .map(|sensor| Runner::new(&sensor.graph))
                .collect(),
            actions: play
                .actions
                .iter()
                .map(|action| Runner::new(&action.graph))
                .collect(),
            action_states: vec![ActionState::default(); play.actions.len()],
            action_values: vec![None; play.actions.len()],
            rule_holds: play
                .profiles
                .rules
                .iter()
                .map(|rule| vec![Hold::default(); rule.conditions.len()])
                .collect(),
            rounds_from: None,
            rules_from: None,
            resumed: false,
            seen: None,
            read_once: HashSet::new(),
            unread_sensors: HashSet::new(),
        }
    }

    pub fn rule_timers(&self) -> RuleTimers {
        RuleTimers {
            holds: self.rule_holds.clone(),
            rounds_from: self.rounds_from,
        }
    }

    pub fn resume_rules(&mut self, timers: &RuleTimers) {
        let lengths = |holds: &[Vec<Hold>]| holds.iter().map(Vec::len).collect::<Vec<_>>();
        if lengths(&timers.holds) == lengths(&self.rule_holds) {
            self.rule_holds.clone_from(&timers.holds);
            self.rounds_from = timers.rounds_from;
            self.resumed = true;
        }
    }

    fn follow_clock(&mut self, time: u64) {
        let seen = self.seen.replace(time);
        let ahead = seen.map_or(0, |seen| time.saturating_sub(seen + 1));
        if ahead >= SLEEP_GAP {
            self.rules_from = self.rules_from.map(|from| from + ahead);
        }
        let back = seen.map_or(0, |seen| seen.saturating_sub(time));
        if back == 0 {
            return;
        }
        let earlier = |at: &mut Option<u64>| *at = at.map(|at| at.saturating_sub(back));
        for state in &mut self.action_states {
            earlier(&mut state.high_since);
            earlier(&mut state.read_since);
            earlier(&mut state.ran_at);
            earlier(&mut state.last_run);
        }
        for hold in self.rule_holds.iter_mut().flatten() {
            earlier(&mut hold.since);
            earlier(&mut hold.lost_at);
        }
        earlier(&mut self.rounds_from);
        earlier(&mut self.rules_from);
    }

    pub fn sensors_slept(&mut self, play: &Automation) {
        let graphs = play.sensors.iter().map(|sensor| &sensor.graph);
        let mut remembered: HashSet<&str> = graphs
            .chain(play.actions.iter().map(|action| &action.graph))
            .flat_map(|graph| graph.blocks.iter().zip(graph.remembered()))
            .filter_map(|(block, kept)| match &block.kind {
                Kind::Source { value, .. } if kept => Some(value.as_str()),
                _ => None,
            })
            .collect();
        loop {
            let before = remembered.len();
            for sensor in &play.sensors {
                if remembered.contains(format!("host/{}", sensor.host_id()).as_str()) {
                    remembered.extend(sensor.graph.sources());
                }
            }
            for action in &play.actions {
                if remembered.contains(format!("host/{}", action.host_id()).as_str()) {
                    remembered.extend(action.graph.sources());
                }
            }
            if before == remembered.len() {
                break;
            }
        }
        for (runner, sensor) in self.sensors.iter_mut().zip(&play.sensors) {
            if !remembered.contains(format!("host/{}", sensor.host_id()).as_str()) {
                runner.slept(&sensor.graph, WAKE_GRACE);
            }
        }
    }

    pub fn restart_sensors(&mut self, play: &Automation) {
        self.sensors = play
            .sensors
            .iter()
            .map(|sensor| Runner::new(&sensor.graph))
            .collect();
    }

    pub fn restart_actions(&mut self, play: &Automation) {
        self.actions = play
            .actions
            .iter()
            .map(|action| Runner::new(&action.graph))
            .collect();
        self.action_states = vec![ActionState::default(); play.actions.len()];
        self.action_values = vec![None; play.actions.len()];
    }

    pub fn start_rounds_over(&mut self) {
        self.rounds_from = None;
    }

    pub fn rounds_from(&self) -> Option<u64> {
        self.rounds_from
    }

    pub fn go_on_from(&mut self, rounds: Option<u64>) {
        self.rounds_from = rounds;
    }

    pub fn carried_over(mut self, old: &Automation, new: &Automation) -> Self {
        let mut next = Self::new(new);
        for (index, sensor) in new.sensors.iter().enumerate() {
            let before = old
                .sensors
                .iter()
                .position(|other| other.id == sensor.id && other.graph.same_wiring(&sensor.graph));
            if let Some(before) = before.filter(|before| *before < self.sensors.len()) {
                std::mem::swap(&mut next.sensors[index], &mut self.sensors[before]);
            }
        }
        for (index, action) in new.actions.iter().enumerate() {
            let same = old.actions.get(index).is_some_and(|other| {
                other.name == action.name && other.graph.same_wiring(&action.graph)
            });
            if same && index < self.actions.len() {
                std::mem::swap(&mut next.actions[index], &mut self.actions[index]);
                next.action_states[index] = std::mem::take(&mut self.action_states[index]);
            }
        }
        if old.profiles.rules == new.profiles.rules {
            next.rule_holds = self.rule_holds;
            next.resumed = self.resumed;
        }
        if old.profiles == new.profiles {
            next.rounds_from = self.rounds_from;
        }
        next.rules_from = self.rules_from;
        next.seen = self.seen;
        next.read_once = self.read_once;
        next.unread_sensors = self.unread_sensors;
        let sensors = new.sensors.iter().map(VirtualSensor::host_id);
        let known: HashSet<_> = sensors
            .chain(new.actions.iter().map(OutputAction::host_id))
            .collect();
        next.unread_sensors.retain(|id| {
            id.strip_prefix("host/")
                .is_some_and(|id| known.contains(id))
        });
        next
    }

    pub fn needs_processes(play: &Automation) -> bool {
        let in_graph = |blocks: &[coldplate_ipc::graph::Block]| {
            blocks
                .iter()
                .any(|block| matches!(block.kind, Kind::Process { .. }))
        };
        play.sensors
            .iter()
            .any(|sensor| sensor.active && in_graph(&sensor.graph.blocks))
            || play
                .actions
                .iter()
                .any(|action| action.active && in_graph(&action.graph.blocks))
            || (play.profiles.automatic
                && play
                    .profiles
                    .rules
                    .iter()
                    .flat_map(|rule| &rule.conditions)
                    .any(|condition| matches!(condition, RuleCondition::Process { .. })))
    }

    pub fn sensor(
        &mut self,
        index: usize,
        sensor: &VirtualSensor,
        read: &dyn Fn(&str) -> Option<f64>,
        processes: &HashSet<String>,
        stored: &mut BTreeMap<String, f64>,
        changed: &mut bool,
    ) -> Option<f64> {
        let runner = self.sensors.get_mut(index)?;
        note_read(&mut self.read_once, &sensor.graph, read);
        let mut scope = Scope {
            read,
            processes,
            stored,
            changed,
            owner: format!("sensor/{}", sensor.id),
            read_once: &self.read_once,
            unread_sensors: &self.unread_sensors,
        };
        let value = runner.step(&sensor.graph, &mut scope);
        let id = format!("host/{}", sensor.host_id());
        if runner.unread().is_some() {
            self.unread_sensors.insert(id);
        } else {
            self.unread_sensors.remove(&id);
        }
        value
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "borrows disjoint parts of the session at once"
    )]
    pub fn actions(
        &mut self,
        actions: &[OutputAction],
        time: u64,
        read: &dyn Fn(&str) -> Option<f64>,
        processes: &HashSet<String>,
        stored: &mut BTreeMap<String, f64>,
        changed: &mut bool,
        held: bool,
        alerts_wait: bool,
    ) -> Due {
        self.follow_clock(time);
        self.action_values = vec![None; actions.len()];
        let mut due = Vec::new();
        let mut unread = Vec::new();
        for (index, action) in actions.iter().enumerate() {
            let (Some(runner), Some(state)) = (
                self.actions.get_mut(index),
                self.action_states.get_mut(index),
            ) else {
                continue;
            };
            if !action.active {
                state.high_since = None;
                state.read_since = None;
                state.ran_at = None;
                state.missed = false;
                state.waiting = None;
                continue;
            }
            let mut scope = Scope {
                read,
                processes,
                stored,
                changed,
                owner: format!("action/{index}"),
                read_once: &self.read_once,
                unread_sensors: &self.unread_sensors,
            };
            let value = runner.step(&action.graph, &mut scope);
            self.action_values[index] = value;
            let id = format!("host/{}", action.host_id());
            if runner.unread().is_some() {
                self.unread_sensors.insert(id);
            } else {
                self.unread_sensors.remove(&id);
            }
            let Some(value) = value.filter(|value| *value > 0.0) else {
                state.high_since = None;
                state.read_since = None;
                state.ran_at = None;
                state.missed = false;
                state.waiting = None;
                continue;
            };
            let mut since = *state.high_since.get_or_insert(time);
            let power = !held && matches!(action.action, Action::Computer { .. });
            let unread_id = runner.unread().filter(|_| power).map(str::to_string);
            if runner.unread().is_some() {
                state.read_since = None;
            } else {
                let read_since = *state.read_since.get_or_insert(time);
                if power {
                    since = read_since;
                }
            }
            if unread_id.is_none() {
                state.waiting = None;
            }
            if time < since + u64::from(action.delay) || (alerts_wait && alerts(&action.action)) {
                continue;
            }
            let again = match state.ran_at {
                None => !state.missed,
                Some(ran) => action.repeat > 0 && time >= ran + u64::from(action.repeat),
            };
            let too_soon = action.limit > 0
                && state
                    .last_run
                    .is_some_and(|last| time < last + u64::from(action.limit));
            if again && too_soon && state.ran_at.is_none() {
                state.missed = true;
            }
            if again && !too_soon {
                if let Some(id) = unread_id {
                    if state.waiting.as_ref() != Some(&id) {
                        unread.push((index, id.clone()));
                    }
                    state.waiting = Some(id);
                    continue;
                }
                state.ran_at = Some(time);
                if !held {
                    state.last_run = Some(time);
                    due.push((index, value));
                }
            }
        }
        Due { run: due, unread }
    }

    pub fn note_reads(&mut self, play: &Automation, read: &dyn Fn(&str) -> Option<f64>) {
        let actions = play.actions.iter().map(|action| &action.graph);
        let sensors = play.sensors.iter().map(|sensor| &sensor.graph);
        for graph in actions.chain(sensors) {
            note_read(&mut self.read_once, graph, read);
        }
    }

    pub fn waiting(&self) -> Vec<Option<String>> {
        if self
            .action_states
            .iter()
            .all(|state| state.waiting.is_none())
        {
            return Vec::new();
        }
        self.action_states
            .iter()
            .map(|state| state.waiting.clone())
            .collect()
    }

    /// What the graph of each output action gave last, none for one that is off.
    pub fn action_values(&self) -> &[Option<f64>] {
        &self.action_values
    }

    pub fn fired(&self) -> Vec<Option<u64>> {
        self.action_states
            .iter()
            .map(|state| state.last_run)
            .collect()
    }

    pub fn test(
        &mut self,
        play: &Automation,
        sensor: Option<&str>,
        action: Option<usize>,
        block: u32,
    ) -> bool {
        match (sensor, action) {
            (Some(id), _) => play
                .sensors
                .iter()
                .position(|sensor| sensor.id == id)
                .and_then(|index| Some((self.sensors.get_mut(index)?, &play.sensors[index].graph)))
                .is_some_and(|(runner, graph)| runner.test(graph, block)),
            (None, Some(index)) => self
                .actions
                .get_mut(index)
                .zip(play.actions.get(index))
                .is_some_and(|(runner, action)| runner.test(&action.graph, block)),
            (None, None) => false,
        }
    }

    pub fn ran(&mut self, index: usize, time: u64) {
        if let Some(state) = self.action_states.get_mut(index) {
            state.last_run = Some(time);
        }
    }

    pub fn block_values(&self) -> (BlockValues, BlockValues) {
        let of = |runners: &[Runner]| {
            runners
                .iter()
                .map(|runner| {
                    runner
                        .outputs()
                        .iter()
                        .zip(runner.inputs())
                        .zip(runner.missing())
                        .map(|((output, inputs), missing)| {
                            let value = if output.is_nan() {
                                inputs.first().copied().unwrap_or(f64::NAN)
                            } else {
                                *output
                            };
                            (value.is_finite() && !missing).then_some(value as f32)
                        })
                        .collect()
                })
                .collect()
        };
        (of(&self.sensors), of(&self.actions))
    }

    pub fn profile(
        &mut self,
        profiles: &GlobalProfiles,
        time: u64,
        clock: Clock,
        read: &dyn Fn(&str) -> Option<f64>,
        processes: &HashSet<String>,
        active: u8,
    ) -> (Option<u8>, Vec<Option<bool>>) {
        self.follow_clock(time);
        if !profiles.automatic {
            return (None, vec![None; profiles.rules.len()]);
        }
        let rounds_from = *self.rounds_from.get_or_insert(time);
        let rules_from = *self.rules_from.get_or_insert(time);
        let starting = time < rules_from + FIRST_READ_WAIT;
        let resuming = starting && self.resumed;
        let mut unread = false;
        let mut wanted = None;
        let mut states = Vec::with_capacity(profiles.rules.len());
        for (rule, holds) in profiles.rules.iter().zip(self.rule_holds.iter_mut()) {
            let mut met = !rule.conditions.is_empty();
            for (condition, hold) in rule.conditions.iter().zip(holds.iter_mut()) {
                let (holds_now, delay, release) = match condition {
                    RuleCondition::Compare {
                        value,
                        test,
                        than,
                        to,
                        delay,
                        band,
                        release,
                    } => {
                        let stand_in = resuming && self.unread_sensors.contains(value);
                        let reading = read(value).filter(|_| !stand_in);
                        unread |= reading.is_none() && wanted.is_none();
                        if resuming && reading.is_none() {
                            met &= hold.counting;
                            continue;
                        }
                        let band = if hold.counting { *band } else { 0.0 };
                        (
                            reading.is_some_and(|reading| {
                                test.holds_within(reading, *than, *to, band)
                            }),
                            *delay,
                            if reading.is_some() { *release } else { 0 },
                        )
                    }
                    RuleCondition::Process { name, need } => {
                        (need.holds(name, |name| runs(processes, name)), 0, 0)
                    }
                    RuleCondition::Time { from, to, days } => (
                        RuleCondition::time_holds(*from, *to, *days, clock.seconds, clock.weekday),
                        0,
                        0,
                    ),
                    RuleCondition::Interval {
                        total,
                        start,
                        active,
                    } => (
                        RuleCondition::interval_holds(
                            *total,
                            *start,
                            *active,
                            time.saturating_sub(rounds_from),
                        ),
                        0,
                        0,
                    ),
                };
                if holds_now {
                    hold.lost_at = None;
                    let since = *hold.since.get_or_insert(time);
                    hold.counting |= time >= since + u64::from(delay);
                } else if hold.counting && release > 0 {
                    let lost_at = *hold.lost_at.get_or_insert(time);
                    if time >= lost_at + u64::from(release) {
                        *hold = Hold::default();
                    }
                } else {
                    *hold = Hold::default();
                }
                met &= hold.counting;
            }
            if wanted.is_some() {
                states.push(None);
            } else {
                states.push(Some(met));
                if met && profiles.has(rule.profile) {
                    wanted = Some(rule.profile);
                }
            }
        }
        states.resize(profiles.rules.len(), None);
        if unread && starting && (active == 0 || resuming) {
            return (None, states);
        }
        let none_holds = match profiles.when_none {
            WhenNone::Keep if profiles.has(active) => active,
            _ => profiles.default_or_first(),
        };
        (Some(wanted.unwrap_or(none_holds)), states)
    }
}
