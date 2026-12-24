use std::ops::Range;
use std::time::Duration;

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquastream_xt::SECONDARY_REPORT;
use coldplate_proto::checksum::report_checksum_is_valid;
use coldplate_proto::leakshield;
use coldplate_proto::octo::{self, OVERRIDE_CHANNELS, Override, SAVE_REPORT};

use super::facts::{Facts, Role};
use super::keep::{BACK, GAP, Keep, Log, Login, What, standing};
use super::plan::{Act, Expect, Move, Test, expected, plan, pump_stop, seconds};
use super::readings::{Reading, Turn, reading};
use super::safety::{Flow, Heat, Order, PUMP_STOP, RESTORING, Stop, Watch, judge, may_start};
use super::{
    AQUASTREAM_XT, CELSIUS, Called, D5_NEXT, FULL, HIGH_FLOW, MISSING, OCTO, QUADRO, forms,
};
use crate::record::{Answer, Fault, Link, Recording, Step, Time, Write};

#[path = "ends.rs"]
mod ends;

const SLICE: Duration = Duration::from_millis(50);
const FIRST: Duration = Duration::from_secs(4);
const EACH: Duration = Duration::from_secs(1);
const TRUTH: Duration = Duration::from_secs(10);
const FLOWS: Duration = Duration::from_secs(16);

pub(crate) struct Unit {
    pub key: String,
    pub serial: String,
    pub product: u16,
    pub name: String,
    pub link: Box<dyn Link>,
    pub claimed: bool,
    pub agreed: bool,
    pub called: Vec<Called>,
    pub aquabus: bool,
    pub alarms_off: bool,
    pub least: (u16, u16),
    pub save_by_feature: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PumpTest {
    pub unit: usize,
    pub output: usize,
    pub found: Turn,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Task {
    pub zero: Vec<PumpTest>,
    pub quick: Option<Duration>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    pub device: String,
    pub test: &'static str,
    pub left: u64,
    pub warning: Option<String>,
}

pub(crate) trait Desk {
    fn show(&self, progress: &Progress);
    fn stopped(&self) -> bool;
    fn heat(&self) -> Heat;
}

#[derive(Clone, Debug)]
pub(crate) struct Outcome {
    pub key: String,
    pub steps: Vec<Step>,
    pub whole: bool,
    pub ended: Option<String>,
    pub restored: Result<(), String>,
    pub facts: Facts,
}

impl Outcome {
    pub fn add_to(&self, recording: &mut Recording) {
        let end = recording.reactions.last().map_or(0, |step| {
            step.at + step.status.last().map_or(step.took, |last| last.0)
        });
        let steps = self.steps.iter().map(|step| Step {
            at: step.at + end,
            ..step.clone()
        });
        recording.reactions.extend(steps);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Report {
    pub units: Vec<Outcome>,
    pub stopped: Option<Stop>,
    pub danger: Option<String>,
}

enum Halt {
    All,
    Unit(String),
    Flow(u16),
}

type Go<T = ()> = Result<T, Halt>;

#[derive(Clone, Debug, PartialEq)]
enum Repeat {
    Lanes(Option<(u16, u16)>),
    Sensor(usize, i16),
    Truth,
}

struct Cell {
    unit: Unit,
    facts: Facts,
    watch: Option<Watch>,
    log: Option<Log>,
    settings: Vec<u8>,
    names: Vec<u8>,
    now: Reading,
    heard: Duration,
    repeat: Option<Repeat>,
    repeated: Duration,
    last: Option<Duration>,
    polled: Duration,
    steps: Vec<Step>,
    ended: Option<String>,
    restored: Option<Result<(), String>>,
    frozen: bool,
    finished: bool,
    whole: bool,
}

impl Cell {
    fn pumps(&self) -> Vec<(usize, u16)> {
        let own = !self.frozen || self.settings == self.facts.settings;
        let start = &self.facts.start.outs;
        self.facts
            .lanes()
            .iter()
            .enumerate()
            .filter(|(n, _)| self.facts.pump(*n))
            .filter(|(n, _)| {
                let turned = |t: Option<Turn>| t.is_some_and(|t| t.rpm > 0);
                turned(start.get(*n).copied())
                    || turned(self.facts.found.get(*n).copied().flatten())
            })
            .map(|(n, lane)| (n, if own { 0 } else { lane.floor }))
            .collect()
    }

    fn read(&mut self, time: &dyn Time, names: bool) -> Result<Vec<u8>, String> {
        let forms = forms(self.unit.product);
        let known = forms.and_then(|f| if names { f.names } else { f.settings });
        let Some((id, len)) = known else {
            return Ok(Vec::new());
        };
        let sealed = forms.is_some_and(|f| f.sealed);
        for _ in 0..4 {
            if let Some(last) = self.last {
                time.wait(GAP.saturating_sub(time.now().saturating_sub(last)));
            }
            let read = self.unit.link.feature(id, len);
            self.last = Some(time.now());
            match read {
                Ok(r) if !sealed && !r.is_empty() => return Ok(r),
                Ok(r) if r.len() == len && report_checksum_is_valid(&r) => return Ok(r),
                Err(Fault::Gone) => break,
                _ => {}
            }
        }
        Err(tr("The settings could not be read."))
    }

    fn feeds(&self) -> bool {
        self.facts.board().is_some_and(|b| b.sensors.is_some())
    }
}

struct Runner<'a> {
    cells: Vec<Cell>,
    time: &'a dyn Time,
    desk: &'a dyn Desk,
    began: Duration,
    flow: Flow,
    testing: Option<usize>,
    enough: Option<u16>,
    stop: Option<Stop>,
    halting: bool,
    zero: Option<(usize, usize)>,
    quick: Option<Duration>,
    progress: Progress,
    danger: Option<String>,
}

fn millis(time: Duration) -> u64 {
    time.as_millis() as u64
}

fn spans(patches: &[(usize, Vec<u8>)]) -> Vec<Range<usize>> {
    patches.iter().map(|(at, b)| *at..at + b.len()).collect()
}

impl Runner<'_> {
    fn at(&self) -> u64 {
        millis(self.time.now().saturating_sub(self.began))
    }

    fn hear(&mut self, i: usize, report: Vec<u8>) {
        let Some(now) = reading(self.cells[i].unit.product, &report) else {
            return;
        };
        let at = self.at();
        let time = self.time.now();
        let stopping = self.zero.filter(|(unit, _)| *unit == i).map(|(_, n)| n);
        let cell = &mut self.cells[i];
        if cell.facts.status.is_empty() {
            cell.facts.heard(&report);
        }
        if let Some(step) = cell.steps.last_mut() {
            step.status.push((at.saturating_sub(step.at), report));
        }
        let pumps = cell.pumps();
        cell.heard = time;
        cell.now = now;
        let stop = match &mut cell.watch {
            Some(watch) => watch.hear(time, &cell.now, &pumps, stopping),
            None => None,
        };
        if stop.is_some() {
            self.stop = self.stop.or(stop);
        }
        if self.meter() == Some(i) {
            let level = self
                .cells
                .iter()
                .flat_map(|c| {
                    let outs = &c.now.outs;
                    c.pumps().into_iter().map(|(n, _)| outs[n].power / 100)
                })
                .collect();
            let flow = self.cells[i].now.flow;
            let stop = self.flow.hear(time, level, flow);
            if self.zero.is_none() && stop.is_some() {
                self.enough = self.enough();
                if self.enough.is_none() {
                    self.stop = self.stop.or(stop);
                }
            }
        }
    }

    fn enough(&self) -> Option<u16> {
        let i = self.testing?;
        let first = self.cells[..i].iter().map(|c| c.pumps().len()).sum();
        let ours = first..first + self.cells[i].pumps().len();
        let power = self.flow.enough(&ours)?;
        let lanes = self.cells[i].facts.lanes();
        let mut pumps = lanes.iter().filter(|l| l.role == Role::Pump);
        let rises = pumps.clone().any(|l| l.floor < power);
        (rises && pumps.all(|l| power <= l.rest)).then_some(power)
    }

    fn meter(&self) -> Option<usize> {
        let flows = |c: &Cell| c.watch.is_some() && c.facts.start.flow.is_some();
        let meter = |c: &Cell| c.unit.product == HIGH_FLOW && flows(c);
        self.cells
            .iter()
            .position(meter)
            .or_else(|| self.cells.iter().position(flows))
    }

    fn truth(&self) -> Option<(u16, u16)> {
        let rpm = self
            .cells
            .iter()
            .filter(|c| c.watch.is_some())
            .find_map(|c| {
                let pump = |(n, _): &(usize, u16)| c.facts.called(*n) == Called::Pump;
                let n = c.pumps().into_iter().find(pump)?.0;
                c.now.outs.get(n).map(|t| t.rpm).filter(|&rpm| rpm > 0)
            });
        let flow = self.cells[self.meter()?].now.flow?;
        Some((rpm?, flow.try_into().ok()?))
    }

    fn packet(&self, i: usize) -> Option<Write> {
        let cell = &self.cells[i];
        match cell.repeat.as_ref()? {
            Repeat::Lanes(lanes) => {
                let sensors = cell.facts.board()?.sensors?;
                let mut feed = sensors.read(&cell.facts.status)?;
                if let (Some((fans, pumps)), Some((a, b))) = (lanes, cell.facts.sensors()) {
                    feed[a] = (*fans as i16, CELSIUS);
                    feed[b] = (*pumps as i16, CELSIUS);
                }
                Some(Write::Bulk(sensors.packet(&feed)))
            }
            Repeat::Sensor(slot, value) => {
                let mut report = vec![7];
                for n in 0..8 {
                    let value = if n == *slot { *value } else { MISSING };
                    report.extend(value.to_be_bytes());
                }
                Some(Write::Output(report))
            }
            Repeat::Truth => {
                let (rpm, flow) = self.truth()?;
                let packet = leakshield::feed_packet(Some(rpm), Some(flow)).ok()?;
                Some(Write::Bulk(packet.to_vec()))
            }
        }
    }

    fn free(&self, i: usize) -> bool {
        let now = self.time.now();
        self.cells[i]
            .last
            .is_none_or(|last| now.saturating_sub(last) >= GAP)
    }

    fn tick(&mut self) {
        for i in 0..self.cells.len() {
            loop {
                match self.cells[i].unit.link.input(Duration::ZERO) {
                    Ok(Some(report)) => self.hear(i, report),
                    Ok(None) | Err(Fault::Refused | Fault::NoAnswer) => break,
                    Err(Fault::Gone) => {
                        if self.cells[i].watch.is_some() {
                            self.stop = self.stop.or(Some(Stop::Silent));
                        }
                        break;
                    }
                    Err(Fault::Other(_)) => {
                        self.stop = self.stop.or(Some(Stop::Unguarded));
                        break;
                    }
                }
            }
            let now = self.time.now();
            let cell = &mut self.cells[i];
            let polls = forms(cell.unit.product).is_some_and(|f| f.answers_status);
            if polls && now.saturating_sub(cell.polled) >= EACH && self.free(i) {
                let cell = &mut self.cells[i];
                cell.polled = now;
                let read = cell.unit.link.feature(4, 66);
                cell.last = Some(self.time.now());
                if let Ok(report) = read {
                    self.hear(i, report);
                }
            }
            let every = match self.cells[i].repeat {
                Some(Repeat::Truth) => TRUTH,
                _ => EACH,
            };
            if self.cells[i].repeat.is_some()
                && now.saturating_sub(self.cells[i].repeated) >= every
                && self.free(i)
                && let Some(write) = self.packet(i)
            {
                _ = self.dispatch(i, "", &write, &[]);
                self.cells[i].repeated = now;
            }
            let silent = self.cells[i].watch.as_ref().is_some_and(|w| w.silent(now));
            if silent {
                self.stop = self.stop.or(Some(Stop::Silent));
            }
        }
        if self.stop.is_none() {
            self.stop = if self.desk.stopped() {
                Some(Stop::Person)
            } else {
                self.desk.heat().stop()
            };
        }
    }

    fn wait(&mut self, time: Duration) -> Go {
        let end = self.time.now() + time;
        loop {
            self.tick();
            if self.stop.is_some() && !self.halting {
                return Err(Halt::All);
            }
            if !self.halting
                && let Some(power) = self.enough.take()
            {
                return Err(Halt::Flow(power));
            }
            let now = self.time.now();
            if now >= end {
                return Ok(());
            }
            self.time.wait(SLICE.min(end - now));
        }
    }

    fn gap(&mut self, i: usize) -> Go {
        while !self.free(i) {
            self.wait(SLICE)?;
        }
        Ok(())
    }

    fn dispatch(
        &mut self,
        i: usize,
        test: &'static str,
        write: &Write,
        spans: &[Range<usize>],
    ) -> Result<Answer, String> {
        let truth = self.truth();
        let now = self.time.now();
        let zero = self.zero.filter(|(unit, _)| *unit == i).map(|(_, n)| n);
        let cell = &mut self.cells[i];
        let lanes = matches!(cell.repeat, Some(Repeat::Lanes(Some(_))));
        let order = Order {
            facts: &cell.facts,
            test,
            spans,
            agreed: cell.unit.agreed && cell.log.is_some(),
            claimed: cell.unit.claimed,
            zero,
            settings: &cell.settings,
            names: &cell.names,
            feeding: lanes,
            fresh: cell.watch.as_ref().is_some_and(|w| !w.silent(now)),
            halted: self.stop.is_some(),
            truth,
        };
        judge(&order, write).map_err(|why| {
            trf(
                "The collector’s own safety check held a write back: {0}",
                &[&why],
            )
        })?;
        let sent = match write {
            Write::Feature(r) => cell.unit.link.set_feature(r),
            Write::Output(r) => cell.unit.link.output(r),
            Write::Bulk(r) => cell.unit.link.bulk(r),
        };
        cell.last = Some(self.time.now());
        match sent {
            Ok(()) => Ok(Answer::Ok),
            Err(Fault::Refused) => Ok(Answer::Refused),
            Err(Fault::NoAnswer) => Ok(Answer::None),
            Err(Fault::Gone) => Err(tr("The device is gone.")),
            Err(Fault::Other(why)) => Err(why),
        }
    }

    fn send(
        &mut self,
        i: usize,
        test: &'static str,
        write: Write,
        spans: &[Range<usize>],
        what: Option<What>,
    ) -> Go<Answer> {
        self.gap(i)?;
        if let Some(what) = what {
            let (Write::Feature(r) | Write::Output(r) | Write::Bulk(r)) = &write;
            let log = self.cells[i].log.as_mut();
            let log = log.ok_or_else(|| Halt::Unit(tr("The way back is missing.")))?;
            log.add(what, r).map_err(Halt::Unit)?;
        }
        let at = self.at();
        let answer = self.dispatch(i, test, &write, spans).map_err(Halt::Unit)?;
        let took = self.at() - at;
        self.cells[i].steps.push(Step {
            test,
            at,
            write,
            answer,
            took,
            read: None,
            status: Vec::new(),
        });
        Ok(answer)
    }

    fn read(&mut self, i: usize, names: bool) -> Go<Vec<u8>> {
        self.gap(i)?;
        self.cells[i].read(self.time, names).map_err(Halt::Unit)
    }

    fn settings(
        &mut self,
        i: usize,
        test: &'static str,
        report: Vec<u8>,
        spans: &[Range<usize>],
        loose: bool,
    ) -> Go {
        let write = Write::Feature(report.clone());
        let answer = self.send(i, test, write, spans, Some(What::Settings))?;
        let step = self.cells[i].steps.len() - 1;
        if self.cells[i].unit.product == AQUASTREAM_XT {
            let second = Write::Feature(SECONDARY_REPORT.to_vec());
            self.send(i, test, second, &[], None)?;
        }
        let read = self.read(i, false)?;
        self.cells[i].steps[step].read = Some(read.clone());
        let same = read == report;
        self.cells[i].settings = read.clone();
        if same {
            return Ok(());
        }
        if !loose {
            return Err(Halt::Unit(if answer == Answer::Refused {
                tr("The device refused a setting.")
            } else {
                tr("The device stored something else.")
            }));
        }
        if let Some(log) = &mut self.cells[i].log {
            log.add(What::Settings, &read).map_err(Halt::Unit)?;
        }
        Ok(())
    }

    fn named(
        &mut self,
        i: usize,
        test: &'static str,
        report: Vec<u8>,
        spans: &[Range<usize>],
    ) -> Go {
        self.send(i, test, Write::Feature(report), spans, Some(What::Names))?;
        let read = self.read(i, true)?;
        let known = read == self.cells[i].facts.names;
        if let Some(log) = self.cells[i].log.as_mut().filter(|_| !known) {
            log.add(What::Names, &read).map_err(Halt::Unit)?;
        }
        let cell = &mut self.cells[i];
        if let Some(step) = cell.steps.last_mut() {
            step.read = Some(read.clone());
        }
        cell.names = read;
        Ok(())
    }

    fn save(&mut self, i: usize, test: &'static str) -> Go {
        let report = SAVE_REPORT.to_vec();
        let write = if self.cells[i].unit.save_by_feature {
            Write::Feature(report)
        } else {
            Write::Output(report)
        };
        self.send(i, test, write, &[], None)?;
        self.wait(EACH)?;
        let settings = self.read(i, false)?;
        let names = self.read(i, true)?;
        let cell = &mut self.cells[i];
        if settings != cell.facts.settings || names != cell.facts.names {
            return Err(Halt::Unit(tr("The device stored something else.")));
        }
        match &mut cell.log {
            Some(log) => log.add(What::Saved, &[]).map_err(Halt::Unit),
            None => Ok(()),
        }
    }

    fn repeat(&mut self, i: usize, test: &'static str, repeat: Repeat) -> Go {
        self.cells[i].repeat = Some(repeat);
        let write = self
            .packet(i)
            .ok_or_else(|| Halt::Unit(tr("A reading is missing.")))?;
        self.cells[i].repeated = self.time.now();
        self.send(i, test, write, &[], None)?;
        self.cells[i].repeated = self.time.now();
        Ok(())
    }

    fn overrides(
        &mut self,
        i: usize,
        test: &'static str,
        all: [Override; OVERRIDE_CHANNELS],
    ) -> Go {
        let packet = octo::override_packet(&all).to_vec();
        self.send(i, test, Write::Bulk(packet), &[], Some(What::Overrides))?;
        Ok(())
    }

    fn step(&mut self, i: usize, test: &'static str, one: &Move) -> Go<bool> {
        let facts = &self.cells[i].facts;
        match &one.act {
            Act::Settings(patches) => {
                let report = facts.patched(&facts.frozen(), patches);
                self.settings(i, test, report, &spans(patches), one.loose)?;
            }
            Act::Found => {
                let report = facts.settings.clone();
                self.settings(i, test, report, &[], false)?;
            }
            Act::Save => self.save(i, test)?,
            Act::Names(patches) => {
                let report = facts.patched(&facts.names, patches);
                self.named(i, test, report, &spans(patches))?;
            }
            Act::OldNames => {
                let report = facts.names.clone();
                self.named(i, test, report, &[])?;
            }
            Act::Overrides(all) => self.overrides(i, test, *all)?,
            Act::Lanes { fans, pumps } => {
                self.repeat(i, test, Repeat::Lanes(Some((*fans, *pumps))))?;
            }
            Act::Sensor { slot, value } => {
                self.repeat(i, test, Repeat::Sensor(*slot, *value))?;
            }
            Act::Truth => self.repeat(i, test, Repeat::Truth)?,
            Act::Starve | Act::Quiet => {
                self.gap(i)?;
                if let Some(last) = self.packet(i) {
                    self.send(i, test, last, &[], None)?;
                }
                self.cells[i].repeat = None;
            }
        }
        let hold = match (one.expect, self.quick) {
            (None, Some(quick)) => one.hold.min(quick),
            _ => one.hold,
        };
        self.pass(i, hold, one.expect)
    }

    fn pass(&mut self, i: usize, hold: Duration, expect: Option<Expect>) -> Go<bool> {
        let start = self.time.now();
        let mut met: Option<Duration> = None;
        while self.time.now() < start + hold {
            self.wait(SLICE)?;
            let cell = &self.cells[i];
            if let Some(e) = expect
                && cell.heard > start
                && cell
                    .now
                    .outs
                    .get(e.output)
                    .is_some_and(|t| t.power.abs_diff(e.level) <= 100)
            {
                let met = *met.get_or_insert(cell.heard);
                if self.time.now() >= met + 2 * EACH {
                    return Ok(true);
                }
            }
        }
        Ok(expect.is_none() || met.is_some())
    }

    fn run_test(&mut self, i: usize, test: &Test) -> Go {
        let mut proofs = 0;
        let mut held = true;
        for (k, one) in test.moves.iter().enumerate() {
            let met = self.step(i, test.name, one)?;
            if one.expect.is_some() {
                proofs += 1;
                held &= met;
                if !met {
                    break;
                }
            }
            if test.name == "drives" && k % 2 == 0 {
                let cell = &mut self.cells[i];
                let turn = cell.now.outs.get(k / 2).copied();
                cell.facts.found.resize(k / 2 + 1, None);
                cell.facts.found[k / 2] = turn;
            }
        }
        if proofs > 0 && self.cells[i].facts.net.is_none() {
            self.cells[i].facts.net = Some(held);
            if !held {
                let frozen = self.cells[i].facts.frozen();
                self.settings(i, test.name, frozen, &[], false)?;
            }
        }
        if self.cells[i].repeat.is_none() && self.cells[i].feeds() {
            self.cells[i].repeat = Some(Repeat::Lanes(None));
        }
        Ok(())
    }

    fn later(&self, i: usize) -> u64 {
        self.cells
            .iter()
            .enumerate()
            .filter(|(k, c)| *k != i && c.log.is_some() && !c.finished)
            .map(|(_, c)| expected(&c.facts, &[]))
            .sum()
    }

    fn say(&mut self, i: usize, test: &'static str, left: u64) {
        self.progress = Progress {
            device: self.cells[i].unit.name.clone(),
            test,
            left: left + 30,
            warning: self.danger.clone(),
        };
        self.desk.show(&self.progress);
    }

    fn alone(&mut self, i: usize) -> Go {
        let mut done = Vec::new();
        loop {
            let tests = plan(&self.cells[i].facts);
            let Some(test) = tests.into_iter().find(|t| !done.contains(&t.name)) else {
                return Ok(());
            };
            let left = expected(&self.cells[i].facts, &done) + self.later(i);
            self.say(i, test.name, left);
            self.testing = Some(i);
            let run = self.run_test(i, &test);
            self.testing = None;
            match run {
                Err(Halt::Flow(power)) => self.flow_back(i, test.name, power)?,
                other => {
                    other?;
                    done.push(test.name);
                }
            }
        }
    }

    fn flow_back(&mut self, i: usize, test: &'static str, power: u16) -> Go {
        self.flow.again();
        let safe = self.cells[i].facts.safe();
        self.settings(i, test, safe, &[], false)?;
        if self.cells[i].feeds() {
            self.cells[i].repeat = Some(Repeat::Lanes(None));
        }
        self.pass(i, FLOWS, None)?;
        let facts = &mut self.cells[i].facts;
        facts.least.1 = power;
        facts.flow_floor = Some(power);
        Ok(())
    }

    fn watched(&mut self, i: usize, zero: &[PumpTest]) -> Go {
        let pumps: Vec<_> = zero.iter().filter(|z| z.unit == i).collect();
        for one in &pumps {
            let found = &mut self.cells[i].facts.found;
            if found.len() <= one.output {
                found.resize(one.output + 1, None);
            }
            found[one.output] = Some(one.found);
        }
        let proof = plan(&self.cells[i].facts)
            .into_iter()
            .find(|t| t.moves.iter().any(|m| m.expect.is_some()));
        if let Some(proof) = proof {
            self.say(i, proof.name, seconds(std::slice::from_ref(&proof)));
            self.run_test(i, &proof)?;
        }
        for one in pumps {
            let Some(test) = pump_stop(&self.cells[i].facts, one.output) else {
                continue;
            };
            self.say(i, test.name, seconds(std::slice::from_ref(&test)));
            self.zero = Some((i, one.output));
            let run = self.stop_pump(i, one.output, &test);
            self.zero = None;
            run?;
        }
        Ok(())
    }

    fn warn(&mut self) {
        self.progress.warning = Some(standing());
        self.desk.show(&self.progress);
    }

    fn stop_pump(&mut self, i: usize, n: usize, test: &Test) -> Go {
        let mut slow = false;
        for one in &test.moves {
            let starts = match &one.act {
                Act::Lanes { pumps, .. } => {
                    let again = slow && *pumps == FULL;
                    slow = *pumps == 0;
                    again
                }
                Act::Settings(_) if self.cells[i].unit.product == D5_NEXT => {
                    let again = slow;
                    slow = one.hold == Duration::from_secs(10) && !again;
                    again
                }
                _ => false,
            };
            if !starts {
                self.step(i, PUMP_STOP, one)?;
                continue;
            }
            let short = Move {
                hold: BACK,
                ..one.clone()
            };
            self.step(i, PUMP_STOP, &short)?;
            if self.cells[i].now.outs.get(n).is_none_or(|t| t.rpm == 0) {
                self.warn();
                self.stop = self.stop.or(Some(Stop::PumpStopped));
                return Err(Halt::All);
            }
            self.pass(i, one.hold.saturating_sub(BACK), None)?;
        }
        Ok(())
    }
}

fn fact(unit: &Unit) -> Facts {
    Facts {
        product: unit.product,
        called: unit.called.clone(),
        aquabus: unit.aquabus,
        alarms_off: unit.alarms_off,
        least: unit.least,
        ..Facts::default()
    }
}

pub(crate) fn run(
    units: Vec<Unit>,
    task: &Task,
    keep: &Keep,
    login: &Login,
    desk: &dyn Desk,
    time: &dyn Time,
) -> Report {
    let began = time.now();
    let cells = units
        .into_iter()
        .map(|unit| Cell {
            facts: fact(&unit),
            unit,
            watch: None,
            log: None,
            settings: Vec::new(),
            names: Vec::new(),
            now: Reading::default(),
            heard: Duration::ZERO,
            repeat: None,
            repeated: Duration::ZERO,
            last: None,
            polled: Duration::ZERO,
            steps: Vec::new(),
            ended: None,
            restored: None,
            frozen: false,
            finished: false,
            whole: false,
        })
        .collect();
    let mut runner = Runner {
        cells,
        time,
        desk,
        began,
        flow: Flow::default(),
        testing: None,
        enough: None,
        stop: None,
        halting: false,
        zero: None,
        quick: task.quick,
        progress: Progress::default(),
        danger: None,
    };
    let tests = runner.all(task, keep, login);
    let refused = tests.err();
    if runner.stop.is_some() {
        runner.calm();
    }
    runner.halting = true;
    runner.progress.test = RESTORING;
    runner.progress.left = 30;
    desk.show(&runner.progress);
    for i in 0..runner.cells.len() {
        runner.put_back(i, keep);
    }
    if !keep.waits() {
        login.remove();
    }
    let units = runner
        .cells
        .into_iter()
        .map(|cell| Outcome {
            key: cell.unit.key,
            steps: cell.steps,
            whole: cell.whole,
            ended: cell.ended.or_else(|| refused.clone()),
            restored: cell.restored.unwrap_or(Ok(())),
            facts: cell.facts,
        })
        .collect();
    Report {
        units,
        stopped: runner.stop,
        danger: runner.danger,
    }
}

impl Runner<'_> {
    fn all(&mut self, task: &Task, keep: &Keep, login: &Login) -> Result<(), String> {
        let end = self.time.now() + FIRST;
        while self.time.now() < end {
            if self.wait(SLICE).is_err() {
                return Ok(());
            }
            if self.cells.iter().all(|c| !c.facts.status.is_empty()) {
                break;
            }
        }
        let now = self.time.now();
        for cell in &mut self.cells {
            if !cell.facts.status.is_empty() {
                let first = cell.facts.start.clone();
                cell.watch = Some(Watch::new(cell.unit.product, &[], first, now));
            }
        }
        let known: Vec<_> = self.cells.iter().map(|c| &c.facts).collect();
        may_start(&known, self.desk.heat())?;
        let mut order: Vec<usize> = (0..self.cells.len()).collect();
        order.sort_by_key(|&i| match self.cells[i].unit.product {
            QUADRO => 0,
            OCTO => 1,
            D5_NEXT => 2,
            _ => 3,
        });
        for &i in &order {
            match self.open(i, keep, login) {
                Ok(()) => {}
                Err(Halt::All | Halt::Flow(_)) => return Ok(()),
                Err(Halt::Unit(why)) => {
                    self.cells[i].ended = Some(why);
                    self.leave(i, keep);
                }
            }
        }
        self.alarms();
        for i in order {
            if self.cells[i].log.is_none() || self.cells[i].ended.is_some() {
                continue;
            }
            let run = if task.zero.is_empty() {
                self.alone(i)
            } else {
                self.watched(i, &task.zero)
            };
            self.cells[i].finished = true;
            match run {
                Ok(()) => self.cells[i].whole = true,
                Err(Halt::All | Halt::Flow(_)) => return Ok(()),
                Err(Halt::Unit(why)) => {
                    self.cells[i].ended = Some(why);
                    if self.rest(i).is_err() {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}
