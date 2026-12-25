use coldplate_proto::octo::{Fan, FanMode, NameSlot, Names, Setting, Settings, SoftwareSensor};

use crate::graph::{Graph, Input, Kind};
use crate::i18n::{tr, trf};
use crate::values::{self, Source};
use crate::{FanOverride, HostSensorInfo, Request, is_pump};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnprovenOutput {
    Poweradjust3,
    Aquaero4SetPower,
}

impl UnprovenOutput {
    fn of(id: &str) -> Option<Self> {
        if id.starts_with("poweradjust3/") && id.ends_with("/output") {
            Some(Self::Poweradjust3)
        } else if id.starts_with("aquaero4/") && id.contains("/set-power/") {
            Some(Self::Aquaero4SetPower)
        } else {
            None
        }
    }
}

pub fn is_set_power(host_id: &str) -> bool {
    UnprovenOutput::of(host_id) == Some(UnprovenOutput::Aquaero4SetPower)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoweradjustLink {
    pub pump: Fan,
    pub fan: Fan,
    pub sensor: Option<SoftwareSensor>,
    pub part: usize,
    pub output: UnprovenOutput,
    source: String,
    meter: String,
}

impl PoweradjustLink {
    pub fn is_set_power(&self) -> bool {
        self.output == UnprovenOutput::Aquaero4SetPower && self.sensor.is_none()
    }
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

const FIRST_KERNEL_SLOT: usize = 5;

pub fn reads_set_power(
    id: &str,
    feeds: &[Option<String>],
    sensors: &[crate::VirtualSensor],
) -> bool {
    let mut pending = vec![id.to_owned()];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let slot = if let Some(host) = id.strip_prefix("host/") {
            if is_set_power(host) {
                return true;
            }
            if let Some(key) = host.strip_prefix("virtual/")
                && let Some(sensor) = sensors.iter().find(|s| s.active && s.id == key)
            {
                pending.extend(wired_sources(&sensor.graph).into_iter().map(str::to_owned));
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

pub fn triggered_by_set_power(
    graph: &Graph,
    feeds: &[Option<String>],
    sensors: &[crate::VirtualSensor],
) -> bool {
    wired_sources(graph)
        .into_iter()
        .any(|id| reads_set_power(id, feeds, sensors))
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

#[derive(PartialEq, Eq)]
pub struct PoweradjustControl {
    fan: Option<Fan>,
    sensor: Option<SoftwareSensor>,
    part: usize,
    pub output: UnprovenOutput,
    source: String,
    meter: String,
}

pub fn poweradjust_controls(
    settings: Option<&Settings>,
    overrides: &[FanOverride],
    feeds: &[Option<String>],
    sensors: &[crate::VirtualSensor],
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
                let copied = || {
                    (host.starts_with("hwmon/octo") && reads_set_power(&id, feeds, sensors))
                        .then_some(UnprovenOutput::Aquaero4SetPower)
                };
                if let Some(output) = UnprovenOutput::of(host).or_else(copied) {
                    controls.push(PoweradjustControl {
                        fan,
                        sensor,
                        part,
                        output,
                        source: source.into(),
                        meter: host.into(),
                    });
                } else if let Some(key) = host.strip_prefix("virtual/")
                    && let Some(value) = sensors.iter().find(|s| s.active && s.id == key)
                {
                    pending.extend(wired_sources(&value.graph).into_iter().map(str::to_owned));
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
    sensors: &[crate::VirtualSensor],
) -> Vec<PoweradjustLink> {
    let mut links = Vec::new();
    let controls = poweradjust_controls(Some(settings), overrides, feeds, sensors);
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
                        output: control.output,
                        source: control.source.clone(),
                        meter: control.meter.clone(),
                    });
                }
            }
        }
    }
    links
}

pub fn remove_links(overrides: &mut [FanOverride], links: &[PoweradjustLink]) {
    for link in links {
        if let Some(one) = overrides.get_mut(link.fan.index()) {
            match link.part {
                0 => one.input_source.clear(),
                1 => one.output_source.clear(),
                _ => one.scale_source.clear(),
            }
        }
    }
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

    pub fn slowed_by_source(
        &self,
        sensor: SoftwareSensor,
        now: Option<&str>,
        next: Option<&str>,
        host: &[HostSensorInfo],
    ) -> Vec<String> {
        if now == next {
            return Vec::new();
        }
        let feeds = next.is_some_and(|id| {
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

    pub fn toggle(
        &self,
        fan: Fan,
        on: bool,
        links: impl Fn(&[Option<bool>]) -> Vec<PoweradjustLink>,
    ) -> Toggle {
        let pump = (on != is_pump(None, &self.name(fan))).then_some(on);
        let request = Request::MarkPump {
            fan: fan.number() as u8,
            pump,
        };
        let lost = self.lost(fan, pump);
        let mut marks = self.marks.to_vec();
        marks.resize(Fan::COUNT, None);
        marks[fan.index()] = pump;
        let mut unlinked = links(&marks);
        unlinked.retain(|link| on && link.is_set_power() && link.pump == fan);
        let mut unlinked: Vec<Fan> = unlinked.iter().map(|link| link.fan).collect();
        unlinked.dedup();
        if lost.pump || !unlinked.is_empty() {
            Toggle::Ask(Question {
                lost,
                unlinked,
                request,
            })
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
    unlinked: Vec<Fan>,
    request: Request,
}

impl Question {
    pub fn lost(&self) -> &Lost {
        &self.lost
    }

    pub fn marks(&self) -> bool {
        !self.unlinked.is_empty()
    }

    pub fn lines(&self, names: &Names) -> Vec<String> {
        let mut lines = self.lost.lines(names);
        lines.extend(self.unlinked.iter().map(|&fan| {
            if fan == self.lost.fan {
                tr("This output follows Set power of an aquaero 4. Marking it as a pump removes that link. Its speed may change.")
            } else {
                // i18n: a line of the question before an output is marked as a pump; {0} is the name of the fan output it follows
                trf(
                    "This output follows {0}, which follows Set power of an aquaero 4. Marking this output as a pump removes that link. The speed of both may change.",
                    &[&names.get(NameSlot::Fan(fan))],
                )
            }
        }));
        lines
    }

    pub fn key(&self) -> String {
        let unlinked = self.unlinked.iter().map(|fan| format!("-{}", fan.number()));
        self.lost.key() + &unlinked.collect::<String>()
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
    fn switching_a_pump_off_requires_confirmation_of_the_lost_protection() {
        let (mut settings, mut names) = blank();
        settings.set_mode(fan(7), FanMode::Follows(fan(3))).unwrap();
        settings.set_mode(fan(3), FanMode::Follows(fan(5))).unwrap();
        let mut marks = vec![None; Fan::COUNT];
        marks[6] = Some(true);
        let marked = Marks::new(&settings, &names, &marks);

        let off = marked.toggle(fan(7), false, |_| Vec::new());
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
            marked.toggle(fan(2), true, |_| Vec::new()),
            Toggle::Send(Request::MarkPump {
                fan: 2,
                pump: Some(true)
            })
        );

        names.set(NameSlot::Fan(fan(2)), "Loop pump").unwrap();
        let named = Marks::new(&settings, &names, &marks);
        let Toggle::Ask(question) = named.toggle(fan(2), false, |_| Vec::new()) else {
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
