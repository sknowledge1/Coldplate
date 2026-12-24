use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Duration;

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquastream_xt::{FAN_POWER_OFFSET, SECONDARY_REPORT};
use coldplate_proto::checksum::report_checksum_is_valid;
use coldplate_proto::{leakshield, octo};

use super::facts::{Facts, Role};
use super::readings::{Reading, serious};
use super::{
    AQUAERO, AQUASTREAM_XT, BOOST, Called, D5_NEXT, FALLBACK, FARBWERK_360, FLAGS, FULL, HIGH_FLOW,
    HOLD, HOT, LEAKSHIELD, MAXIMUM, MINIMUM, MISSING, MODE, OCTO, POINTS, POWERS, PRESET, QUADRO,
    REST, SETUP, SOURCE, WARMTHS, forms, word,
};
use crate::record::Write;

pub(crate) const QUIET: Duration = Duration::from_secs(5);
const WARMER: i32 = 500;
const COMPUTER_HOT: i32 = 85;
const WATER_START: i32 = 4_000;
const COMPUTER_START: i32 = 75;
const SETTLED: Duration = Duration::from_secs(10);
pub(crate) const RESTORING: &str = "restore";
pub(crate) const PUMP_STOP: &str = "pump-stop";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Person,
    Silent,
    Restarted,
    WaterWarmer,
    WaterHot,
    NearLimit,
    ComputerHot,
    PumpStopped,
    PumpLow,
    FlowLow,
    Pressure,
    Alarm,
    Unguarded,
}

impl Stop {
    pub fn text(self) -> String {
        match self {
            Self::Person => tr("You stopped the tests."),
            Self::Silent => tr("A device stopped sending readings."),
            Self::Restarted => tr("A device restarted."),
            Self::WaterWarmer => tr("The water got 5 °C warmer."),
            Self::WaterHot => tr("The water reached 45 °C."),
            Self::NearLimit => tr("A temperature came close to the limit of an alarm."),
            Self::ComputerHot => tr("The processor or graphics card reached 85 °C."),
            Self::PumpStopped => tr("A pump lost its speed signal."),
            Self::PumpLow => tr("A pump got less power than planned."),
            Self::FlowLow => tr("The flow stopped or fell below half of its earlier value."),
            Self::Pressure => tr("The LEAKSHIELD’s pressure moved halfway to a limit."),
            Self::Alarm => tr("A device raised an alarm."),
            Self::Unguarded => tr("The helper that restores your settings after a crash ended."),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Heat {
    pub processor: Option<i32>,
    pub graphics: Option<i32>,
}

impl Heat {
    fn highest(self) -> i32 {
        self.processor.max(self.graphics).unwrap_or(0)
    }

    pub fn stop(self) -> Option<Stop> {
        (self.highest() >= COMPUTER_HOT).then_some(Stop::ComputerHot)
    }
}

pub(crate) fn may_start(units: &[&Facts], heat: Heat) -> Result<(), String> {
    if heat.highest() >= COMPUTER_START {
        return Err(trf(
            "The processor or graphics card is at {0} °C. Let the computer cool down and start again.",
            &[&heat.highest()],
        ));
    }
    let water = units
        .iter()
        .filter(|f| matches!(f.product, D5_NEXT | HIGH_FLOW | AQUASTREAM_XT))
        .filter_map(|f| f.start.warm.iter().flatten().max().copied())
        .max();
    match water {
        Some(water) if water >= WATER_START => Err(trf(
            "The water is at {0} °C. Let it cool below 40 °C and start again.",
            &[&(water / 100)],
        )),
        _ => Ok(()),
    }
}

fn limits(product: u16, settings: &[u8]) -> Vec<Option<i32>> {
    let signed = |at| i32::from(word(settings, at) as i16);
    match product {
        OCTO => (0..4)
            .map(|n| (word(settings, 0x650) & 1 << (8 + n) != 0).then(|| signed(0x652 + 2 * n)))
            .collect(),
        D5_NEXT => vec![(word(settings, 0x320) & 4 != 0).then(|| signed(0x324))],
        HIGH_FLOW => [(2, 0x2A0), (4, 0x2A2)]
            .map(|(bit, at)| {
                (settings.get(0x29B).is_some_and(|on| on & bit != 0)).then(|| signed(at))
            })
            .into(),
        _ => Vec::new(),
    }
}

fn flow_alarm(product: u16, settings: &[u8]) -> bool {
    match product {
        OCTO => word(settings, 0x650) & 1 << 12 != 0,
        D5_NEXT => word(settings, 0x320) & 3 != 0,
        HIGH_FLOW => settings.get(0x29B).is_some_and(|on| on & 1 != 0),
        _ => false,
    }
}

fn warm_alarm(product: u16, settings: &[u8], start: &Reading) -> bool {
    limits(product, settings)
        .iter()
        .zip(&start.warm)
        .any(|(limit, now)| matches!((limit, now), (Some(limit), Some(now)) if limit - now < 600))
}

pub(crate) fn together(all: &mut [&mut Facts]) {
    let flow = all.iter().any(|f| flow_alarm(f.product, &f.settings));
    let warm = all
        .iter()
        .any(|f| warm_alarm(f.product, &f.settings, &f.start));
    let truth = all.iter().any(|f| f.pump_turns()) && all.iter().any(|f| f.start.flow.is_some());
    for f in all {
        f.flow_alarm = flow;
        f.warm_alarm = warm;
        f.truth = truth && f.product == LEAKSHIELD;
    }
}

pub(crate) struct Watch {
    product: u16,
    settings: Vec<u8>,
    first: Reading,
    limits: Vec<Option<i32>>,
    heard: Duration,
    zero: u8,
    low: u8,
}

impl Watch {
    pub fn new(product: u16, settings: &[u8], first: Reading, now: Duration) -> Self {
        Self {
            product,
            settings: settings.to_vec(),
            limits: limits(product, settings),
            first,
            heard: now,
            zero: 0,
            low: 0,
        }
    }

    pub fn silent(&self, now: Duration) -> bool {
        now.saturating_sub(self.heard) > QUIET
    }

    fn pressure(&self, now: &Reading) -> bool {
        let (Some([start, least, most]), Some([now, ..])) = (self.first.pressure, now.pressure)
        else {
            return false;
        };
        least < start && start < most && (2 * now <= start + least || 2 * now >= start + most)
    }

    pub fn hear(
        &mut self,
        at: Duration,
        now: &Reading,
        pumps: &[(usize, u16)],
        stopping: Option<usize>,
    ) -> Option<Stop> {
        self.heard = at;
        if now.starts != self.first.starts {
            return Some(Stop::Restarted);
        }
        let alarm = |r: &Reading| serious(self.product, &self.settings, r.alarm);
        if alarm(now) & !alarm(&self.first) != 0 {
            return Some(Stop::Alarm);
        }
        for (n, (was, now)) in self.first.warm.iter().zip(&now.warm).enumerate() {
            let (&Some(was), &Some(now)) = (was, now) else {
                continue;
            };
            if was < HOT && now >= HOT {
                return Some(Stop::WaterHot);
            }
            if now >= was + WARMER {
                return Some(Stop::WaterWarmer);
            }
            if let Some(&Some(limit)) = self.limits.get(n)
                && was < limit - 100
                && now >= limit - 100
            {
                return Some(Stop::NearLimit);
            }
        }
        if self.pressure(now) {
            return Some(Stop::Pressure);
        }
        let mut zero = self.first.pump_rpm.is_some_and(|r| r > 0)
            && now.pump_rpm == Some(0)
            && stopping.is_none();
        let mut low = false;
        for &(n, floor) in pumps.iter().filter(|(n, _)| Some(*n) != stopping) {
            let Some(turn) = now.outs.get(n) else {
                continue;
            };
            zero |= turn.rpm == 0 && turn.power > 0;
            low |= turn.power + 100 < floor;
        }
        self.zero = if zero { self.zero + 1 } else { 0 };
        self.low = if low { self.low + 1 } else { 0 };
        if self.zero >= 2 {
            return Some(Stop::PumpStopped);
        }
        (self.low >= 2).then_some(Stop::PumpLow)
    }
}

#[derive(Default)]
pub(crate) struct Flow {
    level: Vec<u16>,
    since: Duration,
    settled: BTreeMap<Vec<u16>, u32>,
    low: u8,
}

impl Flow {
    pub fn hear(&mut self, at: Duration, level: Vec<u16>, flow: Option<u32>) -> Option<Stop> {
        if level != self.level {
            self.level = level;
            self.since = at;
            self.low = 0;
        }
        if at.saturating_sub(self.since) < SETTLED {
            return None;
        }
        let now = flow.unwrap_or(0);
        let low = match self.settled.get(&self.level) {
            Some(&before) => now * 2 < before,
            None if now > 0 => {
                self.settled.insert(self.level.clone(), now);
                false
            }
            None => self.level.iter().any(|&power| power > 0),
        };
        self.low = if low { self.low + 1 } else { 0 };
        (self.low >= 3).then_some(Stop::FlowLow)
    }

    pub fn again(&mut self) {
        self.level.clear();
        self.low = 0;
    }

    pub fn enough(&self, ours: &Range<usize>) -> Option<u16> {
        let above = |level: &Vec<u16>| {
            let mut most = None;
            for (n, (&was, &now)) in level.iter().zip(&self.level).enumerate() {
                if was != now {
                    if was < now || !ours.contains(&n) {
                        return None;
                    }
                    most = most.max(Some(was));
                }
            }
            most
        };
        let same = |level: &&Vec<u16>| level.len() == self.level.len();
        let levels = self.settled.keys().filter(same);
        levels.filter_map(above).min().map(|percent| percent * 100)
    }
}

pub(crate) struct Order<'a> {
    pub facts: &'a Facts,
    pub test: &'static str,
    pub spans: &'a [Range<usize>],
    pub agreed: bool,
    pub claimed: bool,
    pub zero: Option<usize>,
    pub settings: &'a [u8],
    pub names: &'a [u8],
    pub feeding: bool,
    pub fresh: bool,
    pub halted: bool,
    pub truth: Option<(u16, u16)>,
}

type Verdict = Result<(), &'static str>;

fn need(met: bool, why: &'static str) -> Verdict {
    if met { Ok(()) } else { Err(why) }
}

fn fields(product: u16) -> Vec<Range<usize>> {
    let effects = |first: usize, count: usize| (0..count).map(move |n| first + 70 * n + 3);
    let one = |at: usize| at..at + 1;
    match product {
        OCTO => [0x08..0x0A, 0x12..0x302]
            .into_iter()
            .chain(effects(0x307, 12).map(one))
            .collect(),
        QUADRO => std::iter::once(0x12..0x18A)
            .chain(effects(0x18D, 8).map(one))
            .collect(),
        D5_NEXT => [0x2D..0xEB, 0xED..0xEE, 0x324..0x326]
            .into_iter()
            .chain(effects(0xF0, 8).map(one))
            .collect(),
        HIGH_FLOW => vec![
            0x18..0x1A,
            0x2B..0x45,
            0x292..0x296,
            0x298..0x29A,
            0x29E..0x2A6,
        ],
        FARBWERK_360 => [0x08..0x11, 0x29..0x2B]
            .into_iter()
            .chain((0..20).map(|n| one(0x13 + 70 * n + 1)))
            .collect(),
        AQUAERO => std::iter::once(0x55C..0x59C)
            .chain((0..4).map(|n| 0x21C + 20 * n..0x21E + 20 * n))
            .collect(),
        AQUASTREAM_XT => vec![one(FAN_POWER_OFFSET)],
        _ => Vec::new(),
    }
}

impl Order<'_> {
    fn restoring(&self) -> bool {
        self.test == RESTORING
    }

    fn settings(&self, report: &[u8]) -> Verdict {
        let f = self.facts;
        let known = report == f.settings || report == f.safe() || report == f.frozen();
        if known {
            return Ok(());
        }
        need(!self.restoring(), "only known settings restore a device")?;
        need(!f.settings.is_empty(), "no settings were read")?;
        need(report.len() == f.settings.len(), "the length changed")?;
        let sealed = forms(f.product).is_some_and(|f| f.sealed);
        need(
            !sealed || report_checksum_is_valid(report),
            "the checksum is wrong",
        )?;
        let end = report.len() - if sealed { 2 } else { 0 };
        let fields = fields(f.product);
        let frozen = f.frozen();
        for at in 0..end {
            if report[at] == f.settings[at] {
                continue;
            }
            need(
                fields.iter().any(|r| r.contains(&at)),
                "this byte must stay",
            )?;
            need(
                report[at] == frozen[at] || self.spans.iter().any(|r| r.contains(&at)),
                "this byte is not part of the test",
            )?;
        }
        self.outputs(report)?;
        self.others(report)
    }

    fn outputs(&self, report: &[u8]) -> Verdict {
        let f = self.facts;
        let Some(board) = f.board() else {
            return need(
                super::board(f.product).is_none_or(|b| {
                    b.outs.iter().all(|o| {
                        report[o.setup..o.setup + SETUP] == f.settings[o.setup..o.setup + SETUP]
                            && report[o.control..o.control + 85]
                                == f.settings[o.control..o.control + 85]
                    })
                }),
                "an aquaero controls these outputs",
            );
        };
        let lanes = f.lanes();
        let proven = f.net == Some(true);
        let sources = [f.source(false), f.source(true)];
        for (n, (out, lane)) in board.outs.iter().zip(&lanes).enumerate() {
            let zero =
                self.zero == Some(n) && self.test == PUMP_STOP && f.called(n) == Called::Pump;
            let setup = &report[out.setup..out.setup + SETUP];
            let control = &report[out.control..out.control + 85];
            let pump = f.pump(n);
            if pump {
                need(setup[FLAGS] & BOOST == 0, "no start boost on a pump")?;
                need(word(setup, MINIMUM) == 0, "a pump keeps its limits")?;
                need(word(control, PRESET) <= FULL, "above 100 %")?;
            }
            if control[MODE] == 0 {
                need(
                    word(control, PRESET) >= lane.floor.max(REST),
                    "a fixed power below the limit",
                )?;
                need(word(setup, MAXIMUM) >= REST, "a maximum below the limit")?;
                continue;
            }
            let spare = f.called(n) == Called::Empty && control[MODE] == 2;
            need(
                lane.role != Role::Still || spare,
                "this output keeps its power",
            )?;
            need(word(setup, FALLBACK) == FULL, "the fallback must be 100 %")?;
            need(word(setup, MAXIMUM) == FULL, "the maximum must be 100 %")?;
            let source = Some(word(control, SOURCE));
            let water = f.product == D5_NEXT;
            match control[MODE] {
                2 => {
                    need(sources.contains(&source), "a curve on another sensor")?;
                    need(water || self.feeding, "nobody feeds the sensor")?;
                    let least = (0..POINTS)
                        .map(|i| word(control, POWERS + 2 * i))
                        .min()
                        .unwrap_or(0);
                    need(zero || least >= lane.floor, "a curve below the limit")?;
                    need(proven || least >= REST, "the fallback is not proven")?;
                    if water {
                        let net = f.hot().is_some_and(|hot| {
                            (0..POINTS).any(|i| {
                                i32::from(word(control, WARMTHS + 2 * i) as i16) <= hot
                                    && (i..POINTS).all(|j| word(control, POWERS + 2 * j) == FULL)
                            })
                        });
                        need(net, "the curve must give 100 % in warmer water")?;
                    }
                }
                1 => {
                    need(!pump, "a pump follows a curve only")?;
                    need(sources.contains(&source), "a target on another sensor")?;
                    let held = setup[FLAGS] & HOLD != 0 && word(setup, MINIMUM) >= REST;
                    need(
                        held || proven && !water && self.feeding,
                        "the target may stop the fan",
                    )?;
                    need(held || lane.floor == 0, "a target below the limit")?;
                }
                other => {
                    need(!pump && !water && proven, "only a fan may follow")?;
                    let leader = usize::from(other - 3);
                    need(
                        lane.floor == 0
                            && leader != n
                            && lanes.get(leader).is_some_and(|l| l.role != Role::Still)
                            && report[board.outs[leader].control + MODE] < 3,
                        "a fan may follow only a tested output",
                    )?;
                }
            }
        }
        Ok(())
    }

    fn others(&self, report: &[u8]) -> Verdict {
        let f = self.facts;
        let same = |r: Range<usize>| report[r.clone()] == f.settings[r];
        match f.product {
            OCTO => need(!f.flow_alarm || same(0x08..0x0A), "the flow alarm is on"),
            QUADRO => Ok(()),
            D5_NEXT => {
                let on = word(&f.settings, 0x320);
                need(report[0xED] <= f.settings[0xED], "brighter light")?;
                need(
                    on & 4 == 0 || same(0x2D..0x2F) && same(0x324..0x326),
                    "the temperature alarm is on",
                )
            }
            HIGH_FLOW => {
                let on = f.settings[0x29B];
                for (bit, spans) in [
                    (1, vec![0x2F..0x45, 0x29E..0x2A0]),
                    (2, vec![0x2B..0x2D, 0x2A0..0x2A2]),
                    (4, vec![0x2D..0x2F, 0x2A2..0x2A4]),
                    (8, vec![0x292..0x296, 0x2A4..0x2A6]),
                ] {
                    need(
                        on & bit == 0 || spans.into_iter().all(same),
                        "this alarm is on",
                    )?;
                }
                Ok(())
            }
            FARBWERK_360 => need(report[0x10] <= f.settings[0x10], "brighter light"),
            AQUASTREAM_XT => need(
                f.stream_rest().is_some() && report[FAN_POWER_OFFSET] >= 153,
                "a fan below 60 % or not in manual mode",
            ),
            AQUAERO => self.aquaero(report),
            _ => Err("no settings test for this device"),
        }
    }

    fn aquaero(&self, report: &[u8]) -> Verdict {
        let f = self.facts;
        let free = f.free_preset().map(|n| 0x55C + 2 * n);
        for n in 0..32 {
            let at = 0x55C + 2 * n;
            need(
                Some(at) == free || word(report, at) == word(&f.settings, at),
                "an output uses this preset",
            )?;
        }
        for n in 0..4 {
            let block = 0x20C + 20 * n;
            if word(report, block + 0x10) == word(&f.settings, block + 0x10) {
                continue;
            }
            need(
                f.aquaero_fan() == Some(n),
                "this output keeps its controller",
            )?;
            let at = free.ok_or("no free preset")?;
            need(
                usize::from(word(report, block + 0x10)) == 0x5C + (at - 0x55C) / 2,
                "another controller",
            )?;
            let (least, most) = (word(report, block + 4), word(report, block + 6));
            let span = u32::from(most.saturating_sub(least));
            let power = u32::from(least) + u32::from(word(report, at)) * span / 10_000;
            need(power + 1 >= u32::from(REST), "a fan below 60 %")?;
        }
        Ok(())
    }

    fn names(&self, report: &[u8]) -> Verdict {
        let f = self.facts;
        if report == f.names {
            return Ok(());
        }
        need(!self.restoring(), "only the old names restore a device")?;
        need(report.len() == f.names.len(), "the length changed")?;
        need(report_checksum_is_valid(report), "the checksum is wrong")?;
        let same = (0..report.len() - 2).all(|at| {
            report[at] == f.names[at] || at >= 3 && self.spans.iter().any(|r| r.contains(&at))
        });
        need(same, "this name is not part of the test")
    }

    fn feed(&self, packet: &[u8]) -> Verdict {
        let f = self.facts;
        let sensors = f
            .board()
            .and_then(|b| b.sensors)
            .ok_or("no software sensors here")?;
        let owner = sensors.read(&f.status).ok_or("no status was read")?;
        need(packet.len() == 51 + sensors.tail, "the length changed")?;
        need(report_checksum_is_valid(packet), "the checksum is wrong")?;
        let ours = f.sensors();
        for (n, (value, unit)) in owner.into_iter().enumerate() {
            if ours.is_some_and(|(a, b)| n == a || n == b) {
                continue;
            }
            need(
                word(packet, 1 + 2 * n) == value as u16 && packet[33 + n] == unit,
                "another software sensor",
            )?;
        }
        Ok(())
    }

    fn overrides(&self, packet: &[u8]) -> Verdict {
        let f = self.facts;
        let owner = f.overrides.ok_or("no overrides here")?;
        need(packet.len() == 63, "the length changed")?;
        need(report_checksum_is_valid(packet), "the checksum is wrong")?;
        if packet == octo::override_packet(&owner)
            || packet == octo::override_packet(&[octo::Override::NONE; 10])
        {
            return Ok(());
        }
        need(!self.restoring(), "only known overrides restore a device")?;
        for n in 0..10 {
            let [input, output, scale] = [1, 21, 41].map(|at| word(packet, at + 2 * n) as i16);
            let neutral = (input, output, scale) == (0, 0, 1_000);
            need(
                neutral || n < 8 && !f.pump(n) && input >= 0 && output >= 0 && scale >= 1_000,
                "an override below the net",
            )?;
        }
        Ok(())
    }
}

pub(crate) fn judge(o: &Order, write: &Write) -> Verdict {
    let f = o.facts;
    let forms = forms(f.product).ok_or("this device is read only")?;
    need(o.agreed, "nobody agreed to tests on this device")?;
    need(o.claimed, "the device is not claimed")?;
    if !o.restoring() {
        need(!o.halted, "the tests were stopped")?;
        need(o.fresh, "the readings are too old")?;
    }
    let id = |known: Option<(u8, usize)>| known.map(|(id, _)| id);
    match write {
        Write::Feature(r) | Write::Output(r) if r[..] == octo::SAVE_REPORT => {
            need(forms.saves, "this device is not saved")?;
            need(
                o.settings == f.settings && o.names == f.names,
                "only the settings as found are saved",
            )
        }
        Write::Feature(r) if r.first().copied() == id(forms.settings) => o.settings(r),
        Write::Feature(r) if !r.is_empty() && r.first().copied() == id(forms.names) => o.names(r),
        Write::Feature(r) if f.product == AQUASTREAM_XT => {
            need(r[..] == SECONDARY_REPORT, "an unknown command")
        }
        Write::Output(r) if f.product == AQUAERO => {
            need(r.len() == 17 && r[0] == 7, "an unknown command")?;
            need(f.free_sensor() == Some(7), "a software sensor is in use")?;
            need(
                (0..7).all(|n| word(r, 1 + 2 * n) == MISSING as u16),
                "another software sensor",
            )
        }
        Write::Bulk(r) if f.product == LEAKSHIELD => {
            let (rpm, flow) = o.truth.ok_or("no true readings")?;
            let packet =
                leakshield::feed_packet(Some(rpm), Some(flow)).map_err(|_| "no reading")?;
            need(r[..] == packet, "only the true readings")
        }
        Write::Bulk(r) if r.first() == Some(&4) => o.feed(r),
        Write::Bulk(r) if r.first() == Some(&0x0C) => o.overrides(r),
        _ => Err("an unknown command"),
    }
}
