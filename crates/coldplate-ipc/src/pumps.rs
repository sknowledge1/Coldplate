use coldplate_proto::octo::{Fan, FanMode, NameSlot, Names, Setting, Settings, SoftwareSensor};

use crate::graph::{Graph, Input, Kind};
use crate::i18n::trf;
use crate::values::{self, Source};
use crate::{
    Action, Category, Deed, FanOverride, GlobalProfiles, HostSensorInfo, OutputAction, Request,
    RuleCondition, SensorScaling, is_pump,
};

pub fn loses_protection(before: Option<bool>, after: Option<bool>, name: &str) -> bool {
    is_pump(before, name) && !is_pump(after, name)
}

pub fn chain(settings: &Settings, pump: Fan) -> Vec<Fan> {
    let mut chain = vec![pump];
    let mut fan = pump;
    while chain.len() < Fan::COUNT {
        let leader = settings.mode(fan).leader();
        let Some(leader) = leader.filter(|leader| *leader != pump) else {
            break;
        };
        chain.push(leader);
        fan = leader;
    }
    chain
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoweradjustLink {
    pub pump: Fan,
    pub fan: Fan,
    pub sensor: Option<SoftwareSensor>,
    pub part: usize,
    source: String,
    meter: String,
}

fn wired_sources(graph: &Graph) -> Vec<&str> {
    let mut pending: Vec<_> = graph
        .blocks
        .iter()
        .filter(|b| b.kind == Kind::Out)
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut sources = Vec::new();
    while let Some(block) = pending.pop() {
        if !seen.insert(block.id) {
            continue;
        }
        if let Kind::Source { value, .. } = &block.kind {
            sources.push(value.as_str());
        }
        for port in 0..block.kind.ports().len() {
            if let Input::From { from } = block.input(port)
                && let Some(input) = graph.block(from)
            {
                pending.push(input);
            }
        }
    }
    sources
}

/// What Coldplate works out itself: virtual sensors and the readings of output
/// actions. Protection has to look through both.
#[derive(Clone, Copy, Default)]
pub struct Worked<'a> {
    pub sensors: &'a [crate::VirtualSensor],
    pub actions: &'a [OutputAction],
}

impl<'a> Worked<'a> {
    /// Of what is switched on, by the ID of its reading without `host/`.
    pub fn graph(self, host: &str) -> Option<&'a Graph> {
        if let Some(id) = host.strip_prefix("virtual/") {
            let known = self.sensors.iter().find(|one| one.active && one.id == id);
            return known.map(|one| &one.graph);
        }
        let id = host.strip_prefix("output/")?;
        let known = self.actions.iter().find(|one| one.active && one.id == id);
        known.map(|one| &one.graph)
    }
}

pub fn is_set_power(host_id: &str) -> bool {
    host_id.starts_with("aquaero4/") && host_id.contains("/set-power/")
}

const FIRST_KERNEL_SLOT: usize = 5;

pub fn reads_set_power(id: &str, feeds: &[Option<String>], worked: Worked) -> bool {
    reads(id, feeds, worked, &is_set_power)
}

fn reads(
    id: &str,
    feeds: &[Option<String>],
    worked: Worked,
    wanted: &dyn Fn(&str) -> bool,
) -> bool {
    let mut pending = vec![id.to_owned()];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let slot = if let Some(host) = id.strip_prefix("host/") {
            if wanted(host) {
                return true;
            }
            if let Some(graph) = worked.graph(host) {
                pending.extend(wired_sources(graph).into_iter().map(str::to_owned));
            }
            host.strip_prefix("hwmon/octo")
                .and_then(|rest| rest.rsplit_once("/temp")?.1.parse::<usize>().ok())
                .and_then(|number| number.checked_sub(FIRST_KERNEL_SLOT))
        } else if let Some(Source::Software(slot, _)) = Source::parse(&id, &[], &[]) {
            Some(slot.index())
        } else {
            None
        };
        if let Some(Some(fed_by)) = slot.and_then(|slot| feeds.get(slot)) {
            pending.push(format!("host/{fed_by}"));
        }
    }
    false
}

pub fn triggered_by_set_power(graph: &Graph, feeds: &[Option<String>], worked: Worked) -> bool {
    wired_sources(graph)
        .into_iter()
        .any(|id| reads_set_power(id, feeds, worked))
}

pub fn follows_set_power(over: &FanOverride, feeds: &[Option<String>], worked: Worked) -> bool {
    over.linked
        && [&over.input_source, &over.output_source, &over.scale_source]
            .iter()
            .any(|id| reads_set_power(id, feeds, worked))
}

fn override_inputs(overrides: &[FanOverride], fan: Fan) -> impl Iterator<Item = (usize, &str)> {
    overrides
        .get(fan.index())
        .filter(|link| link.linked)
        .into_iter()
        .flat_map(|link| {
            [
                link.input_source.as_str(),
                link.output_source.as_str(),
                link.scale_source.as_str(),
            ]
            .into_iter()
            .enumerate()
            .filter(|(_, id)| !id.is_empty())
        })
}

pub struct Automated<'a> {
    pub octo: Option<(&'a str, Marks<'a>)>,
    pub overrides: &'a [FanOverride],
    pub feeds: &'a [Option<String>],
    pub worked: Worked<'a>,
    pub profiles: &'a GlobalProfiles,
}

impl Automated<'_> {
    fn reads(&self, id: &str, host: &str) -> bool {
        reads(id, self.feeds, self.worked, &|read| read == host)
    }

    fn pump_reads(&self, marks: &Marks, pump: Fan, host: &str) -> bool {
        chain(marks.settings, pump).into_iter().any(|fan| {
            let slot = marks.settings.fed_by(fan);
            let fed = slot.and_then(|slot| self.feeds.get(slot.index())?.as_ref());
            fed.is_some_and(|id| self.reads(&format!("host/{id}"), host))
                || override_inputs(self.overrides, fan).any(|(_, id)| self.reads(id, host))
        })
    }

    fn sets_octo(&self, profile: u8) -> bool {
        let place = usize::from(profile).checked_sub(1);
        let profile = place.and_then(|place| self.profiles.profiles.get(place));
        profile.is_some_and(|profile| {
            profile.actions.iter().any(|deed| {
                matches!((deed, &self.octo), (Deed::DeviceProfile { serial, .. }, Some((octo, _)))
                    if serial.is_empty() || serial == octo)
            })
        })
    }

    pub fn needing_value(&self, host: &str) -> (Vec<Fan>, Vec<String>) {
        let mut actions: Vec<_> = self
            .worked
            .actions
            .iter()
            .filter(|action| action.active)
            .collect();
        actions.retain(|one| {
            wired_sources(&one.graph)
                .iter()
                .any(|id| self.reads(id, host))
        });
        let mut rules = self.profiles.rules.iter().filter(|rule| {
            self.profiles.automatic
                && rule.conditions.iter().any(|condition| {
                    matches!(condition, RuleCondition::Compare { value, .. } if self.reads(value, host))
                })
        });
        let every = rules.any(|rule| self.sets_octo(rule.profile));
        let mut pumps = Vec::new();
        if let Some((_, marks)) = &self.octo {
            pumps = marks.pumps(None);
            pumps.retain(|&pump| every || self.pump_reads(marks, pump, host));
        }
        actions.retain(|one| match one.action {
            Action::None => false,
            Action::Computer { .. } => true,
            _ => matches!(one.category, Category::Warning | Category::Error),
        });
        let names = actions.iter().map(|one| one.name.clone()).collect();
        (pumps, names)
    }

    pub fn needing_profile(&self, profile: u8) -> Vec<Fan> {
        let used = self.profiles.automatic
            && (self.profiles.default_or_first() == profile
                || self
                    .profiles
                    .rules
                    .iter()
                    .any(|rule| rule.profile == profile));
        let marks = self.octo.as_ref().map(|(_, marks)| marks);
        marks
            .filter(|_| used && self.sets_octo(profile))
            .map_or_else(Vec::new, |marks| marks.pumps(None))
    }
}

#[derive(PartialEq, Eq)]
pub struct PoweradjustControl {
    fan: Option<Fan>,
    sensor: Option<SoftwareSensor>,
    part: usize,
    source: String,
    meter: String,
}

pub fn poweradjust_controls(
    settings: Option<&Settings>,
    overrides: &[FanOverride],
    feeds: &[Option<String>],
    worked: Worked,
) -> Vec<PoweradjustControl> {
    let mut controls = Vec::new();
    let mut trace = |source: &str, fan, sensor, part| {
        let mut pending = vec![source.to_owned()];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(host) = id.strip_prefix("host/") {
                if host.starts_with("poweradjust3/") && host.ends_with("/output") {
                    controls.push(PoweradjustControl {
                        fan,
                        sensor,
                        part,
                        source: source.into(),
                        meter: host.into(),
                    });
                } else if let Some(graph) = worked.graph(host) {
                    pending.extend(wired_sources(graph).into_iter().map(str::to_owned));
                }
                continue;
            }
            let feed = |slot: SoftwareSensor| {
                feeds
                    .get(slot.index())?
                    .as_ref()
                    .map(|id| format!("host/{id}"))
            };
            match Source::parse(&id, &[], &[]) {
                Some(Source::Software(slot, _)) => pending.extend(feed(slot)),
                Some(Source::Fan(output, _)) => {
                    let chain = settings.map_or_else(|| vec![output], |s| chain(s, output));
                    for f in chain {
                        pending.extend(settings.and_then(|s| s.fed_by(f)).and_then(feed));
                        pending.extend(override_inputs(overrides, f).map(|(_, id)| id.to_owned()));
                    }
                }
                _ => {}
            }
        }
    };
    for fan in Fan::all() {
        for (part, id) in override_inputs(overrides, fan) {
            trace(id, Some(fan), None, part);
        }
    }
    for slot in SoftwareSensor::all() {
        if let Some(Some(id)) = feeds.get(slot.index()) {
            trace(&format!("host/{id}"), None, Some(slot), 0);
        }
    }
    controls
}

pub fn poweradjust_links(
    settings: &Settings,
    names: &Names,
    marks: &[Option<bool>],
    overrides: &[FanOverride],
    feeds: &[Option<String>],
    worked: Worked,
) -> Vec<PoweradjustLink> {
    let mut links = Vec::new();
    let controls = poweradjust_controls(Some(settings), overrides, feeds, worked);
    for pump in Marks::new(settings, names, marks).pumps(None) {
        for fan in chain(settings, pump) {
            for control in &controls {
                if control.fan == Some(fan)
                    || control.sensor.is_some() && control.sensor == settings.fed_by(fan)
                {
                    links.push(PoweradjustLink {
                        pump,
                        fan,
                        sensor: control.sensor,
                        part: control.part,
                        source: control.source.clone(),
                        meter: control.meter.clone(),
                    });
                }
            }
        }
    }
    links
}

const SOFTWARE_SOURCE_FIRST: usize = 5;
const FULL_POWER: i32 = 10_000;

pub fn could_lower(now: &FanOverride, next: &FanOverride) -> bool {
    let parts = |one: &FanOverride| {
        [
            (one.input_offset, 0.0, &one.input_source),
            (one.output_offset, 0.0, &one.output_source),
            (one.output_scale, 1.0, &one.scale_source),
        ]
        .map(|(typed, neutral, source)| {
            if one.linked {
                (neutral, source.clone())
            } else {
                (typed, String::new())
            }
        })
    };
    let (now, next) = (parts(now), parts(next));
    now[0] != next[0]
        || now
            .iter()
            .zip(&next)
            .any(|((old, old_source), (new, new_source))| old_source != new_source || new < old)
}

pub fn confirm_feed(request: &mut Request, shown: bool) {
    if let Request::SetSoftwareSensor { confirmed, .. }
    | Request::SetSoftwareSensorScale { confirmed, .. } = request
    {
        *confirmed = shown;
    }
}

pub fn affected_pump(pump: Fan) -> String {
    // i18n: {0} is the number of an OCTO output marked as a pump
    trf(
        "This change affects pump output {0}. Check that the pump will keep running.",
        &[&pump.number()],
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lost {
    pub fan: Fan,
    pub pump: bool,
    pub kept_by: Option<Fan>,
    pub led: Vec<(Fan, Fan)>,
}

impl Lost {
    pub fn is_empty(&self) -> bool {
        !self.pump && self.led.is_empty()
    }

    pub fn lines(&self, names: &Names) -> Vec<String> {
        let name = |fan: Fan| names.get(NameSlot::Fan(fan));
        let mut lines = Vec::new();
        if self.pump {
            lines.push(match self.kept_by {
                // i18n: a line of the question before an output stops being taken for a pump; {0} and {1} are names of fan outputs
                Some(pump) => trf(
                    "{0} would no longer be taken for a pump, so Coldplate would stop protecting it as one. The pump {1} still uses its settings.",
                    &[&name(self.fan), &name(pump)],
                ),
                // i18n: a line of the question before an output stops being taken for a pump; {0} is the name of a fan output
                None => trf(
                    "{0} would no longer be taken for a pump, so Coldplate would stop protecting it as one.",
                    &[&name(self.fan)],
                ),
            });
        }
        for &(led, pump) in &self.led {
            // i18n: a line of the question before an output stops being taken for a pump; {0} and {1} are names of fan outputs
            lines.push(trf(
                "{0} gives its settings to the pump {1}, so it would lose that protection too.",
                &[&name(led), &name(pump)],
            ));
        }
        lines
    }

    pub fn key(&self) -> String {
        let led: Vec<String> = self
            .led
            .iter()
            .map(|(led, pump)| format!("{}-{}", led.number(), pump.number()))
            .collect();
        format!(
            "{}.{}.{}.{}",
            self.fan.number(),
            u8::from(self.pump),
            self.kept_by.map_or(0, Fan::number),
            led.join(",")
        )
    }
}

pub struct Marks<'a> {
    settings: &'a Settings,
    names: &'a Names,
    marks: &'a [Option<bool>],
}

impl<'a> Marks<'a> {
    pub fn new(settings: &'a Settings, names: &'a Names, marks: &'a [Option<bool>]) -> Self {
        Self {
            settings,
            names,
            marks,
        }
    }

    pub fn mark(&self, fan: Fan) -> Option<bool> {
        self.marks.get(fan.index()).copied().flatten()
    }

    pub fn name(&self, fan: Fan) -> String {
        self.names.get(NameSlot::Fan(fan))
    }

    pub fn pumps(&self, changed: Option<(Fan, Option<bool>)>) -> Vec<Fan> {
        Fan::all()
            .filter(|&fan| {
                let mark = match changed {
                    Some((which, mark)) if which == fan => mark,
                    _ => self.mark(fan),
                };
                is_pump(mark, &self.name(fan))
            })
            .collect()
    }

    pub fn leaders(&self, pumps: &[Fan]) -> Vec<(Fan, Fan)> {
        let mut led = Vec::new();
        for &pump in pumps {
            for fan in chain(self.settings, pump).into_iter().skip(1) {
                if !pumps.contains(&fan) && !led.iter().any(|(each, _)| *each == fan) {
                    led.push((fan, pump));
                }
            }
        }
        led
    }

    pub fn leader_of(&self, pumps: &[Fan], fan: Fan) -> Option<Fan> {
        pumps
            .iter()
            .copied()
            .find(|&pump| pump != fan && chain(self.settings, pump).contains(&fan))
    }

    pub fn slowed_by_override(
        &self,
        fan: Fan,
        now: &FanOverride,
        next: &FanOverride,
    ) -> Option<Fan> {
        let pumps = self.pumps(None);
        let own = pumps.contains(&fan).then_some(fan);
        own.or_else(|| self.leader_of(&pumps, fan))
            .filter(|_| could_lower(now, next))
    }

    pub fn slowed_by_feed(
        &self,
        request: &Request,
        sources: &[Option<String>],
        scaling: &[SensorScaling],
        host: &[HostSensorInfo],
    ) -> Vec<String> {
        let (number, source, scaled) = match request {
            Request::SetSoftwareSensor { sensor, source, .. } => (*sensor, source.as_deref(), None),
            Request::SetSoftwareSensorScale {
                sensor,
                scale,
                offset,
                ..
            } => (*sensor, None, Some((*scale, *offset))),
            _ => return Vec::new(),
        };
        let Some(sensor) = SoftwareSensor::from_number(usize::from(number)) else {
            return Vec::new();
        };
        let now = sources.get(sensor.index()).and_then(Option::as_deref);
        let old = scaling.get(sensor.index()).copied().unwrap_or_default();
        let rescaled = now.is_some() && scaled.is_some_and(|next| next != (old.scale, old.offset));
        if !rescaled && (scaled.is_some() || now == source) {
            return Vec::new();
        }
        let feeds = rescaled
            || source.is_some_and(|id| {
                let found = host.iter().find(|one| one.id == id);
                values::can_feed_device(id)
                    && found.is_some_and(|one| values::fed_in_hundredths(one.unit))
            });
        let source = i32::try_from(SOFTWARE_SOURCE_FIRST + sensor.index()).ok();
        let question = |pump: Fan| {
            let leader = *chain(self.settings, pump).last()?;
            let reads = matches!(
                self.settings.mode(leader),
                FanMode::Curve | FanMode::TargetTemperature
            );
            if !reads || Some(self.settings.get(Setting::Source(leader))) != source {
                return None;
            }
            if feeds {
                return Some(affected_pump(pump));
            }
            let fallback = self.settings.get(Setting::FallbackPower(leader));
            (fallback < FULL_POWER).then(|| {
                // i18n: {0} is the number of an OCTO output marked as a pump, {1} its fallback power in percent
                trf(
                    "Pump output {0} would lose this source. About 15 s later it runs at its fallback power of {1} %, even if its minimum is higher.",
                    &[&pump.number(), &crate::percent(fallback)],
                )
            })
        };
        self.pumps(None).into_iter().filter_map(question).collect()
    }

    pub fn lost(&self, fan: Fan, after: Option<bool>) -> Lost {
        let pump = loses_protection(self.mark(fan), after, &self.name(fan));
        let after_pumps = self.pumps(Some((fan, after)));
        let kept_by = pump.then(|| self.leader_of(&after_pumps, fan)).flatten();
        let kept: Vec<Fan> = self
            .leaders(&after_pumps)
            .into_iter()
            .map(|(led, _)| led)
            .chain(after_pumps.iter().copied())
            .collect();
        let led = self
            .leaders(&self.pumps(None))
            .into_iter()
            .filter(|(led, _)| !kept.contains(led))
            .collect();
        Lost {
            fan,
            pump,
            kept_by,
            led,
        }
    }

    pub fn toggle(&self, fan: Fan, on: bool) -> Toggle {
        let pump = (on != is_pump(None, &self.name(fan))).then_some(on);
        let request = Request::MarkPump {
            fan: fan.number() as u8,
            pump,
        };
        let lost = self.lost(fan, pump);
        if lost.pump {
            Toggle::Ask(Question { lost, request })
        } else {
            Toggle::Send(request)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Toggle {
    Send(Request),
    Ask(Question),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    lost: Lost,
    request: Request,
}

impl Question {
    pub fn lost(&self) -> &Lost {
        &self.lost
    }

    pub fn confirm(self) -> Request {
        self.request
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{
        FanMode, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    };

    use super::*;

    fn fan(number: usize) -> Fan {
        Fan::from_number(number).unwrap()
    }

    fn blank() -> (Settings, Names) {
        let mut settings = vec![0u8; SETTINGS_REPORT_LEN];
        settings[0] = SETTINGS_REPORT_ID;
        settings[2] = 2;
        seal_report(&mut settings);
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        (
            Settings::from_report(&settings).unwrap(),
            Names::from_report(&names).unwrap(),
        )
    }

    #[test]
    fn deleting_a_value_or_profile_names_the_pumps_and_alarms_that_need_it() {
        let graph = |id: &str| {
            let source = crate::graph::Block::new(2, Kind::source(id), 0.0, 0.0);
            let mut graph = Graph::empty();
            graph.blocks.push(source);
            let out = graph.block_mut(1).unwrap();
            out.set_input(0, Input::From { from: 2 });
            graph
        };
        let sensor = |id: &str, from: &str| crate::VirtualSensor {
            id: id.into(),
            name: id.into(),
            active: true,
            unit: crate::Unit::Celsius,
            keep: false,
            graph: graph(from),
        };
        let action = |name: &str, action, category| OutputAction {
            id: name.to_lowercase(),
            name: name.into(),
            active: true,
            graph: graph("host/virtual/hot"),
            action,
            message: String::new(),
            category,
            delay: 0,
            limit: 0,
            repeat: 0,
            log: false,
        };
        let (mut settings, names) = blank();
        settings.set_mode(fan(7), FanMode::Follows(fan(3))).unwrap();
        for led in [fan(2), fan(3)] {
            settings.set_mode(led, FanMode::Curve).unwrap();
        }
        settings.set(Setting::Source(fan(2)), 5).unwrap();
        settings.set(Setting::Source(fan(3)), 6).unwrap();
        let mut marks = vec![None; Fan::COUNT];
        marks[6] = Some(true);
        let feeds = [Some("virtual/case".into()), Some("virtual/loop".into())];
        let sensors = [
            sensor("hot", "host/input/load"),
            sensor("loop", "host/virtual/hot"),
            sensor("case", "host/input/case"),
            sensor("through", "host/output/note"),
        ];
        let sound = Action::Sound {
            sound: String::new(),
        };
        let power = Action::Computer {
            what: crate::Power::ShutDown,
        };
        let actions = [
            action("Note", sound.clone(), Category::Information),
            action("Warn", sound, Category::Warning),
            action("Stop", power, Category::Information),
        ];
        let mut profiles = GlobalProfiles::default();
        let mut quiet = profiles.profiles[0].clone();
        quiet.actions = vec![Deed::DeviceProfile {
            profile: 2,
            serial: String::new(),
        }];
        profiles.profiles.push(quiet);
        profiles.rules = vec![crate::AutoRule {
            profile: 5,
            conditions: vec![RuleCondition::Compare {
                value: "host/input/case".into(),
                test: crate::Compare::Greater,
                than: 40.0,
                to: 0.0,
                delay: 0,
                band: 0.0,
                release: 0,
            }],
        }];
        let uses = |profiles: &GlobalProfiles, host: &str| {
            let uses = Automated {
                octo: Some(("OCTO", Marks::new(&settings, &names, &marks))),
                overrides: &[],
                feeds: &feeds,
                worked: Worked {
                    sensors: &sensors,
                    actions: &actions,
                },
                profiles,
            };
            match host.strip_prefix("profile/") {
                Some(number) => (uses.needing_profile(number.parse().unwrap()), vec![]),
                None => uses.needing_value(host),
            }
        };
        let alarms = vec!["Warn".to_string(), "Stop".to_string()];
        for host in ["virtual/hot", "input/load"] {
            assert_eq!(uses(&profiles, host), (vec![fan(7)], alarms.clone()));
        }
        assert_eq!(uses(&profiles, "virtual/loop"), (vec![fan(7)], vec![]));
        for host in ["virtual/case", "input/case", "profile/5"] {
            assert_eq!(uses(&profiles, host), (vec![], vec![]), "{host}");
        }
        profiles.automatic = true;
        for host in ["input/case", "profile/5"] {
            assert_eq!(uses(&profiles, host), (vec![fan(7)], vec![]), "{host}");
        }
        assert_eq!(uses(&profiles, "virtual/case"), (vec![], vec![]));
        let worked = Worked {
            sensors: &sensors,
            actions: &actions,
        };
        let hot = |host: &str| host == "input/load";
        assert!(reads("host/virtual/through", &[], worked, &hot));
        let no_actions = Worked {
            actions: &[],
            ..worked
        };
        assert!(!reads("host/virtual/through", &[], no_actions, &hot));
    }

    #[test]
    fn switching_a_pump_off_requires_confirmation_of_the_lost_protection() {
        let (mut settings, mut names) = blank();
        settings.set_mode(fan(7), FanMode::Follows(fan(3))).unwrap();
        settings.set_mode(fan(3), FanMode::Follows(fan(5))).unwrap();
        let mut marks = vec![None; Fan::COUNT];
        marks[6] = Some(true);
        let marked = Marks::new(&settings, &names, &marks);

        let off = marked.toggle(fan(7), false);
        let Toggle::Ask(question) = off else {
            panic!("switching a pump off sent {off:?} without asking");
        };
        assert_eq!(
            question.lost(),
            &Lost {
                fan: fan(7),
                pump: true,
                kept_by: None,
                led: vec![(fan(3), fan(7)), (fan(5), fan(7))],
            }
        );
        assert_eq!(question.confirm(), Request::MarkPump { fan: 7, pump: None });
        assert_eq!(
            marked.toggle(fan(2), true),
            Toggle::Send(Request::MarkPump {
                fan: 2,
                pump: Some(true)
            })
        );

        names.set(NameSlot::Fan(fan(2)), "Loop pump").unwrap();
        let named = Marks::new(&settings, &names, &marks);
        let Toggle::Ask(question) = named.toggle(fan(2), false) else {
            panic!("a pump identified by name lost its protection without asking");
        };
        assert_eq!(
            question.confirm(),
            Request::MarkPump {
                fan: 2,
                pump: Some(false)
            }
        );
    }
}
