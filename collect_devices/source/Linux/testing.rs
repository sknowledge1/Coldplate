use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use coldplate_device::hidraw;
use coldplate_i18n::{tr, trf, trn};
use coldplate_proto::devices::{self, USB_VENDOR_ID};

use crate::access::{self, Access};
use crate::ask::{self, Answers, Output, Said};
use crate::claim::{self, Claim, Clock, Spot};
use crate::comfort::{Awake, Onlooker, Thermometer};
use crate::record::{Answer, Link, Recording, Step, Write};
use crate::signals::Signals;
use crate::trial::exec::{self, Desk, Outcome, Progress, PumpTest, Report, Task, Unit};
use crate::trial::facts::Facts;
use crate::trial::keep::{Choice, Keep, Kept, Login, Restored, unfinished};
use crate::trial::plan::{Act, Test, least, minutes, plan, pump_stop, seconds};
use crate::trial::readings::reading;
use crate::trial::safety::{Heat, RESTORING, Stop, together};
use crate::trial::{Called, forms, save_by_feature, words};

const DEMO: Duration = Duration::from_millis(250);

#[derive(Clone, Debug)]
pub(crate) struct Pump {
    pub output: usize,
    pub text: String,
    pub agreed: bool,
}

#[derive(Clone, Debug)]
struct Done {
    tested: bool,
    kept: bool,
    whole: bool,
    back: bool,
    notes: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Offer {
    pub name: String,
    pub time: String,
    pub changes: Vec<String>,
    pub left_out: Vec<String>,
    pub pumps: Vec<Pump>,
    pub agreed: bool,
    key: String,
    serial: String,
    interface: u8,
    save_by_feature: bool,
    facts: Facts,
    done: Option<Done>,
}

fn facts(recording: &Recording, answers: &Answers) -> Facts {
    let forms = forms(recording.product);
    let file = |form: Option<(u8, usize)>| {
        form.and_then(|(id, _)| recording.files.get(&format!("feature-{id:02x}.bin")))
            .map_or(&[][..], Vec::as_slice)
    };
    let status = recording
        .stream
        .iter()
        .rev()
        .find(|(_, report)| reading(recording.product, report).is_some());
    let mut facts = Facts::new(
        recording.product,
        file(forms.and_then(|f| f.settings)),
        file(forms.and_then(|f| f.names)),
        status.map_or(&[], |(_, report)| report),
    );
    let place = recording.place;
    if let Some(device) = answers.devices.get(&place) {
        let called = device.outputs.iter().map(|output| match output {
            Output::Fan => Called::Fan,
            Output::Pump => Called::Pump,
            Output::Shared => Called::Shared,
            Output::Empty => Called::Empty,
            Output::Unsure => Called::Unsure,
        });
        facts.called = called.collect();
        facts.alarms_off = device.alarms == Said::No;
    }
    facts.aquabus = answers
        .aquabus
        .iter()
        .any(|(&(from, _), &said)| from == place && said != Said::No);
    facts
}

fn turning(facts: &mut Facts) {
    facts.net = Some(true);
    facts.found = facts.start.outs.iter().copied().map(Some).collect();
}

fn pumps(facts: &Facts) -> Vec<Pump> {
    let mut proven = facts.clone();
    turning(&mut proven);
    (0..proven.start.outs.len())
        .filter(|&n| pump_stop(&proven, n).is_some())
        .map(|n| Pump {
            output: n,
            text: words::pump_stop(facts, n),
            agreed: false,
        })
        .collect()
}

pub(crate) fn about() -> [String; 2] {
    [
        tr(
            "Tests show how your devices react. They change settings and put every setting back at the end.",
        ),
        tr(
            "Fans get loud now and then. Coldplate and other programs cannot use a device while it is tested.",
        ),
    ]
}

pub(crate) fn about_pump() -> String {
    tr("This test runs last. It waits until you are back and start it.")
}

pub(crate) fn watch_pump() -> String {
    tr(
        "Stay at the computer and watch the pump. If this program says so, switch the computer off at once.",
    )
}

pub(crate) fn stopping() -> String {
    tr("Stopping. Please wait until your settings are back.")
}

pub(crate) fn title(test: &str) -> String {
    match test {
        "drives" => tr("What each output drives"),
        "expiry" => tr("A software sensor goes silent"),
        "store" => tr("How settings are stored"),
        "range" => tr("Unusual values"),
        "steps" => tr("Power in steps"),
        "holds" => tr("Power held for a while"),
        "jumps" => tr("Power in jumps"),
        "boost" => tr("Start from a standstill"),
        "control" => tr("Automatic control"),
        "override" => tr("Overrides"),
        "name" => tr("Names"),
        "offset" => tr("Temperature offset"),
        "limits" => tr("Alarm limits"),
        "flow" => tr("Flow correction"),
        "preset" => tr("An unused preset"),
        "sensor" => tr("A software sensor"),
        "feed" => tr("Pump speed and flow"),
        "same" => tr("Its own settings"),
        "pump-stop" => tr("The pump stops for ten seconds"),
        RESTORING => tr("Your settings are put back"),
        other => other.to_owned(),
    }
}

pub(crate) fn time_left(seconds: u64) -> String {
    if seconds < 60 {
        return tr("Less than a minute left");
    }
    let minutes = seconds.div_ceil(60) as usize;
    trn(
        "About {n} minute left",
        "About {n} minutes left",
        minutes,
        &[],
    )
}

fn arguments() -> Vec<String> {
    let mut arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let program = std::env::current_exe().unwrap_or_default();
    let named = program.file_name().is_some_and(|n| n == "coldplatectl");
    if named && std::env::var_os("APPIMAGE").is_some() {
        arguments.insert(0, "coldplatectl".into());
    }
    arguments
}

fn login() -> Result<Login, String> {
    let arguments = arguments();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    claim::login_start(&arguments)
}

#[derive(Default)]
pub(crate) struct Tests {
    pub offers: Vec<Offer>,
    pub demo: bool,
    stopped: Option<Stop>,
    danger: Option<String>,
}

impl Tests {
    pub fn offer(copies: &[Recording], answers: &Answers, demo: bool) -> Result<Self, String> {
        let keep = if demo {
            None
        } else {
            login()?;
            Some(Keep::open()?)
        };
        let mut all: Vec<_> = copies.iter().map(|copy| facts(copy, answers)).collect();
        together(&mut all.iter_mut().collect::<Vec<_>>());
        for facts in &mut all {
            facts.least = least(facts);
        }
        let offers = copies.iter().zip(all).map(|(copy, facts)| {
            let settled = keep
                .as_ref()
                .is_none_or(|keep| !keep.unfinished(copy.product, &copy.serial));
            Offer {
                name: ask::label(copies, copy),
                time: words::time(&facts),
                changes: if settled {
                    words::changes(&facts)
                } else {
                    Vec::new()
                },
                left_out: if settled {
                    words::left_out(&facts)
                } else {
                    vec![unfinished()]
                },
                pumps: if settled { pumps(&facts) } else { Vec::new() },
                agreed: false,
                key: copy.key.clone(),
                serial: copy.serial.clone(),
                interface: copy.interface,
                save_by_feature: save_by_feature(
                    copy.product,
                    &copy.reports.values().flatten().copied().collect::<Vec<_>>(),
                ),
                facts,
                done: None,
            }
        });
        Ok(Self {
            offers: offers.collect(),
            demo,
            ..Self::default()
        })
    }

    pub fn time(&self) -> Option<String> {
        let agreed = self.offers.iter().filter(|offer| offer.agreed);
        let minutes: u64 = agreed.map(|offer| minutes(&offer.facts)).sum();
        (minutes > 0).then(|| {
            trn(
                "About {n} minute in all",
                "About {n} minutes in all",
                minutes as usize,
                &[],
            )
        })
    }

    pub fn start(&self, anyway: bool) -> Running {
        let chosen = |offer: &Offer| offer.agreed;
        Running::new(self.chosen(chosen), Vec::new(), self.demo, anyway)
    }

    fn chosen(&self, agreed: impl Fn(&Offer) -> bool) -> Vec<(Offer, bool)> {
        let known = |offer: &&Offer| forms(offer.facts.product).is_some();
        let offers = self.offers.iter().filter(known);
        offers.map(|o| (o.clone(), agreed(o))).collect()
    }

    fn stoppable(&self, offer: &Offer) -> Vec<usize> {
        if self.stopped.is_some() || !offer.done.as_ref().is_some_and(|done| done.whole) {
            return Vec::new();
        }
        let agreed = offer.pumps.iter().filter(|pump| pump.agreed);
        agreed
            .map(|pump| pump.output)
            .filter(|&n| pump_stop(&offer.facts, n).is_some())
            .collect()
    }

    pub fn pump_tests(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for offer in &self.offers {
            for n in self.stoppable(offer) {
                found.push((offer.name.clone(), words::pump_stop(&offer.facts, n)));
            }
        }
        found
    }

    pub fn start_pumps(&self) -> Running {
        let chosen = self.chosen(|offer| !self.stoppable(offer).is_empty());
        let mut zero = Vec::new();
        for (unit, (offer, _)) in chosen.iter().enumerate() {
            for output in self.stoppable(offer) {
                zero.extend(offer.facts.turn(output).map(|found| PumpTest {
                    unit,
                    output,
                    found,
                }));
            }
        }
        Running::new(chosen, zero, self.demo, true)
    }

    pub fn ended(&mut self, copies: &mut [Recording], ended: Ended) -> Result<(), String> {
        let Ended { pumps, report } = ended;
        let mut asked: Vec<(&mut Offer, Outcome)> = Vec::new();
        for offer in &mut self.offers {
            let chosen = if pumps {
                offer.pumps.iter().any(|pump| pump.agreed)
            } else {
                offer.agreed
            };
            let outcome = report.units.iter().find(|unit| unit.key == offer.key);
            asked.extend(outcome.filter(|_| chosen).map(|o| (offer, o.clone())));
        }
        if asked.iter().all(|(_, outcome)| outcome.steps.is_empty()) {
            let mut why: Vec<String> = report.stopped.map(Stop::text).into_iter().collect();
            why.extend(
                asked
                    .iter()
                    .filter_map(|(_, outcome)| outcome.ended.clone()),
            );
            why.dedup();
            if why.is_empty() {
                let left_out = |(_, outcome): &(_, Outcome)| words::left_out(&outcome.facts);
                why.extend(asked.iter().flat_map(left_out));
            }
            return Err(why.join("\n"));
        }
        self.stopped = report.stopped;
        self.danger = report.danger;
        for (offer, outcome) in asked {
            let tested = !outcome.steps.is_empty();
            let whole = outcome.whole && outcome.restored.is_ok();
            let mut kept = false;
            if let Some(copy) = copies.iter_mut().find(|copy| copy.key == offer.key) {
                let less = !tested || copy.tests_complete && !whole;
                kept = !pumps && !copy.reactions.is_empty() && less;
                if !pumps && !kept {
                    copy.reactions.clear();
                    copy.tests_complete = whole;
                }
                if !kept {
                    outcome.add_to(copy);
                }
            }
            let before = offer.done.take().filter(|_| pumps);
            let mut notes = before.as_ref().map_or_else(Vec::new, |d| d.notes.clone());
            let back = outcome.restored.is_ok();
            notes.extend(outcome.ended);
            notes.extend(outcome.restored.err());
            notes.dedup();
            offer.done = Some(Done {
                tested: tested || before.is_some_and(|done| done.tested),
                kept,
                whole,
                back,
                notes,
            });
            offer.agreed = false;
            if !pumps {
                offer.facts = outcome.facts;
            }
        }
        let left: Vec<bool> = self
            .offers
            .iter()
            .map(|offer| {
                offer.pumps.iter().any(|pump| pump.agreed) && self.stoppable(offer).is_empty()
            })
            .collect();
        for (offer, left) in self.offers.iter_mut().zip(left) {
            if let Some(done) = offer.done.as_mut().filter(|_| left && !pumps) {
                done.notes.push(tr("The pump test is left out."));
            }
            for pump in &mut offer.pumps {
                pump.agreed &= !left && !pumps;
            }
        }
        Ok(())
    }

    pub fn danger(&self) -> Option<&str> {
        self.danger.as_deref()
    }

    pub fn back(&self) -> bool {
        let mut done = self.offers.iter().filter_map(|offer| offer.done.as_ref());
        done.all(|done| done.back)
    }

    pub fn told(&self) -> Vec<(String, Vec<String>)> {
        let tested = |offer: &&Offer| offer.done.is_some();
        let mut told = Vec::new();
        for offer in self.offers.iter().filter(tested) {
            let Some(done) = &offer.done else { continue };
            let mut lines = vec![if done.kept {
                tr("The results of the earlier run are kept.")
            } else if done.tested {
                tr("It was tested.")
            } else {
                tr("It was not tested.")
            }];
            lines.extend(done.notes.iter().cloned());
            if !done.kept {
                lines.extend(words::left_out(&offer.facts));
            }
            told.push((offer.name.clone(), lines));
        }
        if told.is_empty() {
            return told;
        }
        let head = match self.stopped {
            None => tr("The tests are done."),
            Some(Stop::Person) => Stop::Person.text(),
            // i18n: {0} is the reason, a whole sentence
            Some(stop) => trf("The tests stopped early. {0}", &[&stop.text()]),
        };
        let settings = if self.back() {
            tr("Every setting is back as it was before.")
        } else {
            tr(
                "Not every setting is back. The next login puts them back. You can also start the collector again and put them back there.",
            )
        };
        told.insert(0, (head, vec![settings]));
        told
    }
}

pub(crate) struct Ended {
    pumps: bool,
    report: Report,
}

pub(crate) enum News {
    Now(Progress),
    Sleeps(String),
    Failed(String),
    Ended(Ended),
}

struct Screen {
    tell: mpsc::Sender<News>,
    stop: Arc<AtomicBool>,
    heat: Thermometer,
}

impl Desk for Screen {
    fn show(&self, progress: &Progress) {
        let _ = self.tell.send(News::Now(progress.clone()));
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Signals::asked()
    }

    fn heat(&self) -> Heat {
        self.heat.read()
    }
}

pub(crate) struct Running {
    stop: Arc<AtomicBool>,
    news: mpsc::Receiver<News>,
    thread: Option<JoinHandle<()>>,
    _signals: Signals,
}

impl Running {
    fn new(chosen: Vec<(Offer, bool)>, zero: Vec<PumpTest>, demo: bool, anyway: bool) -> Self {
        let signals = Signals::heed();
        let stop = Arc::new(AtomicBool::new(false));
        let (tell, news) = mpsc::channel();
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let end = if demo {
                pretend(&chosen, &zero, &tell, &stopped)
            } else {
                let screen = Screen {
                    tell: tell.clone(),
                    stop: stopped,
                    heat: Thermometer::new(),
                };
                test(&chosen, zero, anyway, &screen).unwrap_or_else(News::Failed)
            };
            let _ = tell.send(end);
        });
        Self {
            stop,
            news,
            thread: Some(thread),
            _signals: signals,
        }
    }

    pub fn news(&self) -> Option<News> {
        match self.news.try_recv() {
            Ok(news) => Some(news),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(News::Failed(tr(
                "The tests ended because of a fault in this program. Start the collector again to see whether every setting is back.",
            ))),
        }
    }

    pub fn end(&self) -> News {
        self.stop();
        loop {
            match self.news() {
                Some(News::Now(_)) => {}
                Some(end) => return end,
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Signals::asked()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

fn node(spot: &Spot, interface: u8) -> Option<PathBuf> {
    let nodes = hidraw::nodes(USB_VENDOR_ID).unwrap_or_default();
    nodes
        .into_iter()
        .filter(|node| node.product_id == spot.product && node.usb_device() == spot.port)
        .find(|node| hidraw::interface_number(&node.usb_interface) == Some(interface))?
        .node
}

fn unit(offer: &Offer, agreed: bool, spots: &[Spot], keep: &Keep) -> Result<Unit, String> {
    let gone = || tr("The device is not connected.");
    let same =
        |s: &&Spot| format!("{}-{}", s.port, s.product) == offer.key && s.serial == offer.serial;
    let spot = spots.iter().find(same).ok_or_else(gone)?;
    let link: Box<dyn Link> = if agreed {
        Box::new(Claim::take(spot, keep, true)?)
    } else {
        Box::new(Onlooker::new(
            node(spot, offer.interface).ok_or_else(gone)?,
        )?)
    };
    Ok(Unit {
        key: offer.key.clone(),
        serial: offer.serial.clone(),
        product: spot.product,
        name: offer.name.clone(),
        link,
        claimed: agreed,
        agreed,
        called: offer.facts.called.clone(),
        aquabus: offer.facts.aquabus,
        alarms_off: offer.facts.alarms_off,
        least: offer.facts.least,
        save_by_feature: offer.save_by_feature,
    })
}

fn open<T>(
    chosen: &[(Offer, bool)],
    zero: &mut [PumpTest],
    unit: impl Fn(&Offer, bool) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let mut units = Vec::new();
    for (offer, agreed) in chosen {
        match unit(offer, *agreed) {
            Ok(unit) => units.push(unit),
            // i18n: {0} is a device, {1} the reason
            Err(why) if *agreed => return Err(trf("{0}: {1}", &[&offer.name, &why])),
            Err(_) => {
                let later = zero.iter_mut().filter(|one| one.unit > units.len());
                later.for_each(|one| one.unit -= 1);
            }
        }
    }
    Ok(units)
}

fn test(
    chosen: &[(Offer, bool)],
    mut zero: Vec<PumpTest>,
    anyway: bool,
    screen: &Screen,
) -> Result<News, String> {
    let (login, keep) = (login()?, Keep::open()?);
    let awake = Awake::keep(keep.folder());
    if let (Err(why), false) = (&awake, anyway) {
        return Ok(News::Sleeps(why.clone()));
    }
    let spots = Spot::all();
    let units = open(chosen, &mut zero, |offer, agreed| {
        unit(offer, agreed, &spots, &keep)
    })?;
    let pumps = !zero.is_empty();
    let task = Task { zero, quick: None };
    let report = exec::run(units, &task, &keep, &login, screen, &Clock::default());
    Ok(News::Ended(Ended { pumps, report }))
}

fn pretend(
    chosen: &[(Offer, bool)],
    zero: &[PumpTest],
    tell: &mpsc::Sender<News>,
    stop: &AtomicBool,
) -> News {
    let mut facts: Vec<Facts> = chosen.iter().map(|(o, _)| o.facts.clone()).collect();
    facts.iter_mut().for_each(turning);
    let mut tests: Vec<(usize, Test)> = Vec::new();
    for (i, (_, agreed)) in chosen.iter().enumerate() {
        if zero.is_empty() && *agreed {
            tests.extend(plan(&facts[i]).into_iter().map(|test| (i, test)));
        }
    }
    let stops = zero
        .iter()
        .map(|z| Some((z.unit, pump_stop(&facts[z.unit], z.output)?)));
    tests.extend(stops.flatten());
    let show = |i: usize, test: &'static str, left: u64| {
        let device = chosen
            .get(i)
            .map_or_else(String::new, |(o, _)| o.name.clone());
        let _ = tell.send(News::Now(Progress {
            device,
            test,
            left: left + 30,
            warning: None,
        }));
        std::thread::sleep(DEMO);
    };
    let mut steps: Vec<Vec<Step>> = vec![Vec::new(); chosen.len()];
    let mut at = 0;
    let mut stopped = None;
    let (mut begun, mut cut) = (Vec::new(), Vec::new());
    let mut change = |i: usize, test: &'static str, at: u64, report: Vec<u8>| {
        steps[i].push(Step {
            test,
            at,
            write: Write::Feature(report.clone()),
            answer: Answer::Ok,
            took: 4,
            read: Some(report),
            status: vec![(500, facts[i].status.clone())],
        });
    };
    for (k, (i, test)) in tests.iter().enumerate() {
        let left = tests[k..]
            .iter()
            .map(|(_, test)| seconds(std::slice::from_ref(test)));
        show(*i, test.name, left.sum());
        if stop.load(Ordering::Relaxed) || Signals::asked() {
            stopped = Some(Stop::Person);
            cut.extend(tests[k..].iter().map(|(i, _)| *i));
            break;
        }
        begun.push(*i);
        for one in &test.moves {
            if let Act::Settings(patches) = &one.act {
                let report = facts[*i].patched(&facts[*i].frozen(), patches);
                change(*i, test.name, at, report);
            }
            at += one.hold.as_millis() as u64;
        }
    }
    show(tests.last().map_or(0, |(i, _)| *i), RESTORING, 0);
    for (i, facts) in facts.iter().enumerate() {
        if begun.contains(&i) {
            change(i, RESTORING, at, facts.settings.clone());
        }
    }
    let units = chosen.iter().zip(steps).zip(facts).enumerate();
    let units = units.map(|(i, (((offer, _), steps), facts))| Outcome {
        key: offer.key.clone(),
        steps,
        whole: !cut.contains(&i),
        ended: None,
        restored: Ok(()),
        facts,
    });
    News::Ended(Ended {
        pumps: !zero.is_empty(),
        report: Report {
            units: units.collect(),
            stopped,
            danger: None,
        },
    })
}

#[derive(Clone, Debug)]
pub(crate) struct Earlier {
    name: String,
    kept: Kept,
    keep: Keep,
    pub newer: Vec<String>,
    pub problem: String,
    pub settled: String,
}

pub(crate) fn earlier() -> Vec<Earlier> {
    if Path::new("/.flatpak-info").exists() {
        return Vec::new();
    }
    let Ok(keep) = Keep::open() else {
        return Vec::new();
    };
    let named = |kept: Kept| Earlier {
        name: devices::lookup(kept.baseline.product)
            .map_or_else(|| tr("Unknown model"), |device| device.name.into()),
        kept,
        keep: keep.clone(),
        newer: Vec::new(),
        problem: String::new(),
        settled: String::new(),
    };
    let waiting = keep.pending().into_iter();
    waiting
        .filter(|kept| !claim::held(kept))
        .map(named)
        .collect()
}

pub(crate) fn changed_since() -> String {
    tr(
        "Another program changed settings after the tests. These are not as they were before the tests:",
    )
}

fn wait_for_access() {
    for _ in 0..12 {
        if access::check() == Access::Open {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

impl Earlier {
    pub fn text(&self) -> String {
        // i18n: {0} is a device model, {1} its serial number
        trf(
            "Tests on the {0} {1} ended early. This computer still holds its settings from before the tests.",
            &[&self.name, &self.kept.baseline.serial],
        )
    }

    pub fn leave(&self) {
        claim::give_back(&self.kept);
        wait_for_access();
    }

    pub fn settle(&mut self, back: bool) {
        let _signals = Signals::heed();
        let finish = |choice| claim::finish(&self.kept, &self.keep, choice);
        let base = &self.kept.baseline;
        let settled = !self.keep.unfinished(base.product, &base.serial);
        let end = match (back, self.problem.is_empty()) {
            _ if settled => Ok(Restored::Nothing),
            (true, _) if self.newer.is_empty() => finish(None),
            (true, _) => finish(Some(Choice::PutBack)),
            (false, true) => finish(Some(Choice::KeepNew)),
            (false, false) => claim::discard(&self.kept, &self.keep).map(|()| Restored::Nothing),
        };
        wait_for_access();
        self.problem.clear();
        match end {
            Ok(Restored::Ask(places)) => self.newer = places,
            Ok(_) => {
                self.settled = if back || settled {
                    // i18n: {0} is a device model
                    trf(
                        "Every setting of the {0} is as it was before the tests.",
                        &[&self.name],
                    )
                } else {
                    // i18n: {0} is a device model
                    trf("The {0} keeps its present settings.", &[&self.name])
                }
            }
            Err(why) => self.problem = why,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ask::{Reply, Topic, questions};
    use crate::demo;
    use crate::trial::LEAKSHIELD;
    use crate::trial::readings::Turn;

    fn answered(copies: &[Recording], choice: impl Fn(u8, Topic) -> usize) -> Answers {
        let asked = questions(copies);
        let mut answers = Answers::default();
        answers.expect(&asked);
        for question in &asked {
            let choice = choice(question.place, question.topic);
            answers.give(question, &Reply::Choice(choice));
        }
        answers
    }

    pub(crate) fn started(copies: &[Recording]) -> (Tests, Running) {
        let answers = answered(copies, |_, _| 1);
        let mut tests = Tests::offer(copies, &answers, true).unwrap();
        tests.offers[1].agreed = true;
        let running = tests.start(false);
        tests.demo = false;
        (tests, running)
    }

    fn end(running: &Running) -> Ended {
        loop {
            match running.news() {
                Some(News::Ended(ended)) => return ended,
                Some(News::Sleeps(why) | News::Failed(why)) => panic!("{why}"),
                _ => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    fn finish(tests: &mut Tests, copies: &mut [Recording], running: &Running) {
        tests.ended(copies, end(running)).unwrap();
    }

    #[test]
    fn a_doubt_counts_as_pump_aquabus_and_alarm() {
        let copies = demo::recordings();
        let unsure = answered(&copies, |_, _| 0);
        let quadro = facts(&copies[0], &unsure);
        assert!(!quadro.alarms_off);
        assert_eq!(quadro.called, [Called::Unsure; 4]);
        assert!((0..4).all(|n| quadro.pump(n)));
        let sure = answered(&copies, |_, topic| match topic {
            Topic::Output(3) => 2,
            Topic::Output(_) => 1,
            Topic::Alarms => 2,
            _ => 0,
        });
        let quadro = facts(&copies[0], &sure);
        assert!(quadro.alarms_off);
        assert_eq!(quadro.called[2..], [Called::Fan, Called::Pump]);
        let mut wired = Answers::default();
        for (said, counts) in [(Said::Unsure, true), (Said::Yes, true), (Said::No, false)] {
            wired.aquabus.insert((1, 2), said);
            assert_eq!(facts(&copies[0], &wired).aquabus, counts);
            assert!(!facts(&copies[1], &wired).aquabus);
        }
    }

    #[test]
    fn nothing_is_agreed_until_the_person_says_so() {
        let copies = demo::recordings();
        let answers = answered(&copies, |_, topic| match topic {
            Topic::Output(7) => 2,
            Topic::Alarms => 2,
            _ => 1,
        });
        let tests = Tests::offer(&copies, &answers, true).unwrap();
        assert!(tests.offers.iter().all(|offer| !offer.agreed));
        assert!(tests.offers.iter().all(|offer| !offer.changes.is_empty()));
        assert_eq!(tests.offers[1].pumps.len(), 1);
        assert!(!tests.offers[1].pumps[0].agreed);
        assert_eq!(tests.time(), None);
    }

    #[test]
    fn an_output_with_a_pump_and_fans_gets_no_pump_test() {
        let copies = demo::recordings();
        let offered = |choice| {
            let answers = answered(&copies, |_, topic| match topic {
                Topic::Output(7) => choice,
                Topic::Alarms => 2,
                _ => 1,
            });
            let mut tests = Tests::offer(&copies, &answers, true).unwrap();
            tests.offers.remove(1)
        };
        let (pump, shared) = (offered(2), offered(3));
        assert_eq!((pump.pumps.len(), shared.pumps.len()), (1, 0));
        assert_eq!(shared.changes, pump.changes);
        assert_eq!(pump.left_out, [""; 0]);
        let why =
            "Output 8: the pump test is left out, because the speed shown may be that of a fan.";
        assert_eq!(shared.left_out, [why]);
    }

    #[test]
    fn the_steps_land_in_the_recording_of_the_tested_device() {
        let mut copies = demo::recordings();
        let answers = answered(&copies, |_, topic| match topic {
            Topic::Output(7) => 2,
            Topic::Alarms => 2,
            _ => 1,
        });
        let mut tests = Tests::offer(&copies, &answers, true).unwrap();
        tests.offers[1].agreed = true;
        tests.offers[1].pumps[0].agreed = true;
        let running = tests.start(false);
        finish(&mut tests, &mut copies, &running);
        assert!(copies[0].reactions.is_empty());
        let first = copies[1].reactions.len();
        assert!(first > 0);
        assert_eq!(tests.pump_tests().len(), 1);
        let running = tests.start_pumps();
        finish(&mut tests, &mut copies, &running);
        let steps = &copies[1].reactions;
        assert!(steps[first..].iter().any(|step| step.test == "pump-stop"));
        assert!(steps.is_sorted_by_key(|step| step.at));
        assert!(tests.pump_tests().is_empty());
        assert!(tests.back());
    }

    #[test]
    fn a_missing_device_without_a_yes_does_not_hold_up_the_others() {
        let copies = demo::recordings();
        let answers = answered(&copies, |_, _| 1);
        let mut tests = Tests::offer(&copies, &answers, true).unwrap();
        let names: Vec<_> = tests.offers.iter().map(|o| o.name.clone()).collect();
        let without = |gone: &str| {
            let gone = gone.to_owned();
            move |offer: &Offer, _: bool| {
                let there = (offer.name != gone).then(|| offer.name.clone());
                there.ok_or_else(|| "gone".to_owned())
            }
        };
        tests.offers[1].agreed = true;
        let chosen = tests.chosen(|offer| offer.agreed);
        let mut zero = [PumpTest {
            unit: 1,
            output: 7,
            found: Turn::default(),
        }];
        assert_eq!(
            open(&chosen, &mut zero, without(&names[0])),
            Ok(vec![names[1].clone()])
        );
        assert_eq!(zero[0].unit, 0);
        let why = Err(format!("{}: gone", names[1]));
        assert_eq!(open(&chosen, &mut zero, without(&names[1])), why);
    }

    #[test]
    fn a_run_that_could_test_nothing_says_why() {
        let mut copies = demo::recordings();
        let answers = answered(&copies, |_, _| 1);
        let mut tests = Tests::offer(&copies, &answers, true).unwrap();
        tests.offers[1].agreed = true;
        let outcome = Outcome {
            key: tests.offers[1].key.clone(),
            steps: Vec::new(),
            whole: true,
            ended: None,
            restored: Ok(()),
            facts: Facts {
                product: LEAKSHIELD,
                ..Facts::default()
            },
        };
        let report = Report {
            units: vec![outcome],
            stopped: None,
            danger: None,
        };
        let pumps = false;
        let why = tests.ended(&mut copies, Ended { pumps, report });
        assert!(
            why.unwrap_err()
                .starts_with("The connected devices do not show")
        );
    }

    #[test]
    fn a_run_that_ends_early_never_replaces_a_complete_one() {
        let mut copies = demo::recordings();
        let answers = answered(&copies, |_, _| 1);
        let mut tests = Tests::offer(&copies, &answers, true).unwrap();
        tests.offers[1].agreed = true;
        let running = tests.start(false);
        std::thread::sleep(DEMO * 2);
        running.stop();
        let short = end(&running).report;
        let whole = end(&tests.start(false)).report;
        let mut again = |report: &Report| {
            let mut tests = Tests::offer(&copies, &answers, true).unwrap();
            tests.offers[1].agreed = true;
            let (pumps, report) = (false, report.clone());
            tests.ended(&mut copies, Ended { pumps, report }).unwrap();
            (copies[1].reactions.len(), tests.told())
        };
        let (early, all) = (again(&short).0, again(&whole).0);
        assert!(0 < early && early < all);
        let (mut hot, mut gone, mut changed) = (short.clone(), short.clone(), whole.clone());
        hot.stopped = Some(Stop::WaterHot);
        gone.stopped = None;
        gone.units[1].ended = Some("gone".into());
        changed.units[1].restored = Err("gone".into());
        for report in [&short, &hot, &gone, &changed] {
            let (steps, told) = again(report);
            assert_eq!(steps, all);
            assert_eq!(told[1].1[0], "The results of the earlier run are kept.");
        }
        let mut other = whole.clone();
        other.stopped = Some(Stop::Person);
        other.units[1].steps.truncate(early);
        assert_eq!(again(&other).0, early);
    }

    #[test]
    fn stopping_keeps_the_steps_and_drops_the_pump_test() {
        let mut copies = demo::recordings();
        let answers = answered(&copies, |_, topic| match topic {
            Topic::Output(7) => 2,
            _ => 1,
        });
        let mut tests = Tests::offer(&copies, &answers, true).unwrap();
        tests.offers[1].agreed = true;
        tests.offers[1].pumps[0].agreed = true;
        let running = tests.start(false);
        std::thread::sleep(DEMO * 2);
        running.stop();
        finish(&mut tests, &mut copies, &running);
        assert!(!copies[1].reactions.is_empty());
        assert!(tests.pump_tests().is_empty());
        let told = tests.told();
        assert_eq!(told[0].0, Stop::Person.text());
        assert_eq!(told[0].1, ["Every setting is back as it was before."]);
    }
}
