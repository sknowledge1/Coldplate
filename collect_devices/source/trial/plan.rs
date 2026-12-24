use std::ops::Range;
use std::time::Duration;

use coldplate_proto::aquaero;
use coldplate_proto::aquastream_xt::{FAN_POWER_OFFSET, fan_power_byte};
use coldplate_proto::octo::{OVERRIDE_CHANNELS, Override};

use super::facts::{Facts, Patch, Role, WARMTH, two};
use super::{
    AQUAERO, AQUASTREAM_XT, BOOST, Called, D5_NEXT, FALLBACK, FARBWERK_360, FLAGS, FULL, GAINS,
    HIGH_FLOW, HOLD, LEAKSHIELD, MAXIMUM, MINIMUM, MODE, OCTO, PRESET, PUMP_FLOOR, QUADRO, REST,
    STARTUP, TARGET, VISION, WARMTHS, put, word,
};
use crate::record::TEST_NAMES;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    Settings(Vec<Patch>),
    Found,
    Save,
    Names(Vec<Patch>),
    OldNames,
    Overrides([Override; OVERRIDE_CHANNELS]),
    Lanes { fans: u16, pumps: u16 },
    Starve,
    Sensor { slot: usize, value: i16 },
    Truth,
    Quiet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Expect {
    pub output: usize,
    pub level: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Move {
    pub act: Act,
    pub hold: Duration,
    pub expect: Option<Expect>,
    pub loose: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Test {
    pub name: &'static str,
    pub moves: Vec<Move>,
}

const FANS: [u16; 12] = [
    0, 500, 600, 800, 1_000, 1_200, 2_000, 3_000, 4_000, 6_000, 8_000, 10_000,
];
const PUMPS: [u16; 12] = [
    10_000, 9_000, 8_000, 7_000, 6_000, 5_000, 4_500, 4_000, 3_500, 3_000, 2_500, 2_000,
];
const HOLDS: [(u16, u16); 5] = [
    (2_000, 10_000),
    (4_000, 8_000),
    (6_000, 6_000),
    (8_000, 4_000),
    (10_000, 2_000),
];
const JUMPS: [(u16, u16); 8] = [
    (10_000, 2_000),
    (0, 10_000),
    (5_000, 2_000),
    (3_000, 10_000),
    (6_000, 2_000),
    (0, 10_000),
    (10_000, 2_000),
    (3_000, 10_000),
];
const HIGH: [(u16, u16); 9] = [
    (6_000, 10_000),
    (7_000, 9_000),
    (8_000, 8_000),
    (9_000, 7_000),
    (10_000, 6_000),
    (9_000, 7_000),
    (8_000, 8_000),
    (7_000, 9_000),
    (6_000, 10_000),
];

fn s(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn go(act: Act, seconds: u64) -> Move {
    Move {
        act,
        hold: s(seconds),
        expect: None,
        loose: false,
    }
}

fn set(patches: Vec<Patch>, seconds: u64) -> Move {
    go(Act::Settings(patches), seconds)
}

fn odd(patches: Vec<Patch>, seconds: u64) -> Move {
    Move {
        loose: true,
        ..set(patches, seconds)
    }
}

fn prove(act: Act, seconds: u64, output: usize, level: u16) -> Move {
    Move {
        expect: Some(Expect { output, level }),
        ..go(act, seconds)
    }
}

fn test(name: &'static str, moves: Vec<Move>) -> Test {
    Test { name, moves }
}

fn steps() -> impl Iterator<Item = (u16, u16)> {
    let up = FANS.into_iter().zip(PUMPS);
    up.clone().chain(up.rev().skip(1))
}

impl Facts {
    fn net(&self, zero: Option<usize>) -> Option<Vec<Patch>> {
        let lanes = self.lanes();
        lanes
            .iter()
            .enumerate()
            .filter(|(n, l)| match zero {
                Some(only) => *n == only,
                None => l.role != Role::Still,
            })
            .map(|(n, l)| self.follow_sensor(n, if zero.is_some() { 0 } else { l.floor }))
            .collect()
    }

    fn water(&self, fans: u16, pumps: u16) -> Option<Vec<Patch>> {
        let hot = self.hot()?;
        self.lanes()
            .iter()
            .enumerate()
            .filter(|(_, l)| l.role != Role::Still)
            .map(|(n, l)| {
                let level = if self.pump(n) { pumps } else { fans };
                self.follow_water(n, level.max(l.floor), hot)
            })
            .collect()
    }

    fn preset(&self, n: usize, level: u16) -> Patch {
        two(
            self.board().map_or(0, |b| b.outs[n].control) + PRESET,
            level,
        )
    }

    fn presets(&self, fans: u16, pumps: u16) -> Vec<Patch> {
        self.lanes()
            .iter()
            .enumerate()
            .filter(|(_, l)| l.role != Role::Still)
            .map(|(n, l)| {
                let level = if self.pump(n) { pumps } else { fans };
                self.preset(n, level.max(l.floor).max(REST))
            })
            .collect()
    }

    fn drives(&self) -> Option<Test> {
        let count = self.board()?.outs.len();
        Some(test(
            "drives",
            (0..count)
                .flat_map(|n| [set(vec![self.preset(n, FULL)], 11), set(vec![], 10)])
                .collect(),
        ))
    }

    fn expiry(&self) -> Option<Test> {
        let level = |n| Some((n, self.proof(n)?));
        let (n, level) = self.singles().into_iter().find_map(level)?;
        let at = self.follow_sensor(n, level)?;
        let lanes = |fans| Act::Lanes { fans, pumps: FULL };
        Some(test(
            "expiry",
            vec![
                go(lanes(FULL), 1),
                prove(Act::Settings(vec![at]), 6, n, FULL),
                prove(lanes(REST), 6, n, level),
                prove(Act::Starve, 22, n, FULL),
                prove(lanes(REST), 6, n, level),
                go(lanes(FULL), 2),
            ],
        ))
    }

    fn back(&self) -> Vec<Move> {
        if self.overridden() {
            return Vec::new();
        }
        let mut moves = vec![go(Act::Found, 3), go(Act::Save, 4)];
        if self.freezes() {
            moves.push(set(vec![], 3));
        }
        moves
    }

    fn store(&self) -> Option<Test> {
        let n = *self.singles().first()?;
        let rest = self.lanes()[n].rest;
        let mut moves: Vec<_> = [REST, 7_500, 9_000]
            .map(|level| set(vec![self.preset(n, level.max(rest))], 4))
            .into();
        moves.extend(self.back());
        Some(test("store", moves))
    }

    fn range(&self) -> Option<Test> {
        let mut moves = Vec::new();
        let board = self.board();
        let place = self
            .spare()
            .or_else(|| self.fan().filter(|&n| !self.pump(n)))
            .and_then(|n| Some(board.as_ref()?.outs[n]));
        if let Some(out) = place {
            let gains: Vec<u8> = [40_000u16; 3]
                .iter()
                .flat_map(|g| g.to_be_bytes())
                .collect();
            let limits = [9_000u16, 7_000].iter().flat_map(|l| l.to_be_bytes());
            let mixed = [4_000u16, 2_000, 3_000]
                .iter()
                .flat_map(|w| w.to_be_bytes());
            moves.push(odd(vec![(out.control + GAINS, gains)], 3));
            moves.push(odd(vec![(out.setup + MINIMUM, limits.collect())], 3));
            moves.push(odd(vec![(out.control + WARMTHS, mixed.collect())], 3));
            moves.push(odd(vec![two(out.control + PRESET, 12_000)], 3));
        }
        if self.product == OCTO && !self.flow_alarm {
            moves.push(odd(vec![two(0x08, 1_200)], 3));
        }
        if self.product == D5_NEXT {
            let brightness = self.settings[0xED];
            moves.push(odd(vec![(0xED, vec![brightness / 2])], 3));
        }
        if let Some(board) = board {
            let (first, count) = board.lights;
            let empty = (0..count)
                .map(|n| first + 70 * n + 3)
                .find(|&at| self.settings.get(at) == Some(&0));
            let at = empty.unwrap_or(first + 3);
            moves.extend([0x06, 0x19, 0x20].map(|effect| odd(vec![(at, vec![effect])], 3)));
        }
        if self.product == FARBWERK_360 {
            moves.extend((0..4).map(|n| odd(vec![self.cooler(0x08 + 2 * n)], 4)));
            moves.push(odd(vec![two(0x08, -1_600i16 as u16)], 4));
            moves.push(odd(vec![(0x10, vec![self.settings[0x10] / 2])], 4));
            moves.push(odd(vec![two(0x13 + 22, 300)], 4));
            moves.push(odd(vec![(0x13 + 70 + 1, vec![0x06])], 4));
        }
        if self.freezes() || self.product == FARBWERK_360 {
            moves.push(set(vec![], 3));
        }
        (!moves.is_empty()).then(|| test("range", moves))
    }

    fn run(&self, name: &'static str, levels: &[(u16, u16)], seconds: u64) -> Option<Test> {
        if self.lanes().iter().all(|l| l.role == Role::Still) {
            return None;
        }
        if !self.low() {
            let moves = levels
                .iter()
                .map(|&(fans, pumps)| set(self.presets(fans, pumps), seconds));
            return Some(test(name, moves.chain([set(vec![], 2)]).collect()));
        }
        if self.product == D5_NEXT {
            let moves: Option<Vec<_>> = levels
                .iter()
                .map(|&(fans, pumps)| Some(set(self.water(fans, pumps)?, seconds)))
                .collect();
            let mut moves = moves?;
            moves.push(set(vec![], 2));
            return Some(test(name, moves));
        }
        let mut moves = self.caught(self.net(None)?);
        moves.extend(
            levels
                .iter()
                .map(|&(fans, pumps)| go(Act::Lanes { fans, pumps }, seconds)),
        );
        moves.extend(self.let_go());
        Some(test(name, moves))
    }

    pub fn low(&self) -> bool {
        let lanes = self.lanes();
        let proven = |n: usize| self.proof(n).is_some();
        self.net == Some(true)
            && self.source(false).is_some()
            && if self.product == D5_NEXT {
                self.hot().is_some()
                    && (0..lanes.len()).any(|n| lanes[n].role != Role::Still && proven(n))
            } else {
                self.singles().into_iter().any(proven)
            }
    }

    fn caught(&self, net: Vec<Patch>) -> Vec<Move> {
        let full = Act::Lanes {
            fans: FULL,
            pumps: FULL,
        };
        vec![go(full, 1), set(net, 4)]
    }

    fn let_go(&self) -> [Move; 2] {
        let full = Act::Lanes {
            fans: FULL,
            pumps: FULL,
        };
        [go(full, 2), set(vec![], 2)]
    }

    fn levels(&self) -> [Option<Test>; 3] {
        if !self.low() {
            return [
                self.run("steps", &HIGH, 15),
                self.run("holds", &[HIGH[0], HIGH[2], HIGH[4]], 60),
                self.run("jumps", &[HIGH[0], HIGH[4], HIGH[0], HIGH[4]], 15),
            ];
        }
        let steps: Vec<_> = steps().collect();
        [
            self.run("steps", &steps, 15),
            self.run("holds", &HOLDS, 60),
            self.run("jumps", &JUMPS, 15),
        ]
    }

    fn boost(&self) -> Option<Test> {
        if !self.low() {
            return None;
        }
        let lanes = self.lanes();
        let board = self.board()?;
        let fans: Vec<usize> = (0..lanes.len())
            .filter(|&n| lanes[n].role == Role::Fan && lanes[n].floor == 0)
            .collect();
        if fans.is_empty() {
            return None;
        }
        let flags = || {
            fans.iter()
                .map(|&n| (board.outs[n].setup + FLAGS, vec![BOOST]))
        };
        let starts = [300, 2_500, 4_000];
        if self.product == D5_NEXT {
            let moves: Option<Vec<_>> = starts
                .iter()
                .flat_map(|&level| [(0, 15), (level, 10)])
                .map(|(level, seconds)| {
                    let mut patches = self.water(level, FULL)?;
                    patches.extend(flags());
                    Some(set(patches, seconds))
                })
                .collect();
            let mut moves = moves?;
            moves.push(set(vec![], 2));
            return Some(test("boost", moves));
        }
        let mut net = self.net(None)?;
        net.extend(flags());
        let mut moves = self.caught(net);
        for level in starts {
            for (fans, seconds) in [(0, 15), (level, 10)] {
                moves.push(go(Act::Lanes { fans, pumps: FULL }, seconds));
            }
        }
        moves.extend(self.let_go());
        Some(test("boost", moves))
    }

    fn regulated(&self, n: usize, gains: [u16; 3], target: i32) -> Option<Vec<Patch>> {
        let at = self.board()?.outs[n];
        let source = self.source(false)?;
        let floor = self.lanes()[n].floor;
        let mut record = self.control(n, 1, source, &WARMTH.map(|w| (w as i16, w.max(floor))));
        put(&mut record, TARGET, target as u16);
        for (i, gain) in gains.into_iter().enumerate() {
            put(&mut record, GAINS + 2 * i, gain);
        }
        let mut setup = vec![0; 7];
        if self.product == D5_NEXT || floor > 0 {
            setup[FLAGS] = HOLD;
            put(&mut setup, MINIMUM, floor.max(REST));
        }
        put(&mut setup, MAXIMUM, FULL);
        put(&mut setup, FALLBACK, FULL);
        Some(vec![(at.control, record), (at.setup, setup)])
    }

    fn sensor_control(&self) -> Option<Test> {
        let n = self.fan().filter(|&n| !self.pump(n))?;
        if !self.low() {
            return None;
        }
        let known = self.firmware == 1021 && self.product == OCTO;
        let feed = |fans, seconds| go(Act::Lanes { fans, pumps: FULL }, seconds);
        let floor = self.lanes()[n].floor;
        let (at, mut record) = self.follow_sensor(n, floor)?;
        put(&mut record, STARTUP, 2_000);
        let curve = vec![(at, record)];
        let mut moves = vec![feed(3_000, 1), set(curve.clone(), 15)];
        moves.extend([(1_000, 15), (0, 15), (1_000, 10), (2_500, 15)].map(|(v, t)| feed(v, t)));
        let gains: &[[u16; 3]] = if known {
            &[[1_400, 1_200, 0]]
        } else {
            &[
                [2_500, 0, 0],
                [500, 1_200, 0],
                [1_400, 1_200, 0],
                [2_500, 2_000, 500],
            ]
        };
        for &gains in gains {
            moves.push(set(self.regulated(n, gains, 3_000)?, 2));
            moves.extend([(3_200, 20), (3_100, 20), (2_900, 15)].map(|(v, t)| feed(v, t)));
        }
        let lanes = self.lanes();
        let second = (0..lanes.len()).find(|&m| m != n && lanes[m].role == Role::Fan);
        if let Some(m) = second.filter(|&m| lanes[m].floor == 0) {
            let mut both = curve.clone();
            let at = self.board()?.outs[m].control;
            both.push((at + MODE, vec![3 + n as u8]));
            moves.push(set(both, 2));
            moves.extend([feed(4_000, 15), feed(8_000, 15)]);
        }
        moves.push(set(curve, 2));
        moves.push(feed(2_000, 5));
        moves.push(prove(Act::Starve, 22, n, FULL));
        moves.push(feed(FULL, 2));
        moves.push(set(vec![], 2));
        Some(test("control", moves))
    }

    fn water_control(&self) -> Option<Test> {
        let hot = self.hot()?;
        let warm = hot - 300;
        let below = warm - 200;
        let mut moves = Vec::new();
        let lanes = self.lanes();
        for n in self.fan().into_iter().chain([1]) {
            let tested = lanes[n].role != Role::Still;
            let Some(level) = self.proof(n).filter(|_| tested) else {
                continue;
            };
            moves.push(prove(
                Act::Settings(vec![self.follow_water(n, level, hot)?]),
                8,
                n,
                level,
            ));
            moves.push(prove(
                Act::Settings(vec![self.follow_water(n, level, below)?]),
                8,
                n,
                FULL,
            ));
        }
        if self.fan() == Some(0) && !self.pump(0) {
            let slow = self.regulated(0, [1_400, 1_200, 0], warm - 100)?;
            moves.push(set(slow, 30));
        }
        moves.push(set(vec![], 3));
        Some(test("control", moves))
    }

    fn over(&self) -> Option<Test> {
        self.overrides?;
        let n = self.fan().filter(|&n| !self.pump(n))?;
        if self.net != Some(true) || self.overridden() {
            return None;
        }
        let one = |input_offset, output_offset, output_scale| {
            let mut all = [Override::NONE; OVERRIDE_CHANNELS];
            all[n] = Override {
                input_offset,
                output_offset,
                output_scale,
            };
            go(Act::Overrides(all), 5)
        };
        let feed = |fans| go(Act::Lanes { fans, pumps: FULL }, 5);
        let mut moves = vec![feed(4_000)];
        moves.push(set(vec![self.follow_sensor(n, self.lanes()[n].floor)?], 5));
        moves.extend([
            one(1, 0, 1_000),
            one(1_000, 0, 1_000),
            one(0, 1_000, 1_000),
            one(0, 0, 1_500),
            one(1_000, 1_000, 1_500),
            feed(8_000),
            one(0, 5_000, 1_000),
            one(0, 0, 2_000),
            go(Act::Overrides([Override::NONE; OVERRIDE_CHANNELS]), 5),
        ]);
        moves.extend(self.let_go());
        Some(test("override", moves))
    }

    fn name(&self) -> Option<Test> {
        let slots: Range<usize> = match self.product {
            OCTO => 26..42,
            QUADRO => 24..40,
            HIGH_FLOW => 24..32,
            _ => return None,
        };
        if self.overridden() || self.names.is_empty() {
            return None;
        }
        let empty = |n: &usize| self.names[3 + 24 * n..][..24].iter().all(|&b| b == 0);
        let mut free: Vec<usize> = slots.clone().filter(empty).collect();
        free.extend(slots.rev().filter(|n| !empty(n)));
        let patches = TEST_NAMES.iter().zip(free).map(|(text, slot)| {
            let mut bytes = text.to_vec();
            bytes.resize(24, 0);
            (3 + 24 * slot, bytes)
        });
        let mut moves = Vec::new();
        if self.freezes() {
            moves.push(go(Act::Found, 1));
        }
        moves.push(go(Act::Names(patches.collect()), 1));
        moves.push(go(Act::OldNames, 1));
        moves.push(go(Act::Save, 4));
        if self.freezes() {
            moves.push(set(vec![], 2));
        }
        Some(test("name", moves))
    }

    fn cooler(&self, at: usize) -> Patch {
        let old = word(&self.settings, at) as i16;
        two(
            at,
            (if old < -1_400 { old + 100 } else { old - 100 }) as u16,
        )
    }

    fn other(&self, at: usize) -> Patch {
        let old = word(&self.settings, at);
        two(at, if old >= 100 { old - 10 } else { old + 10 })
    }

    fn meter(&self) -> Vec<Test> {
        let on = self.settings[0x29B];
        let mut offsets = Vec::new();
        for (bit, at) in [(2, 0x2B), (4, 0x2D)] {
            if on & bit == 0 {
                offsets.push(set(vec![self.cooler(at)], 5));
            }
        }
        let mut flow = Vec::new();
        if on & 1 == 0 {
            flow.push(set(
                vec![two(0x31 + 4, word(&self.settings, 0x35).wrapping_add(500))],
                6,
            ));
            for at in [0x2F, 0x30] {
                flow.push(set(vec![(at, vec![self.settings[at] ^ 1])], 5));
            }
        }
        if on & 8 == 0 {
            let more = |at| two(at, word(&self.settings, at).wrapping_add(5));
            flow.push(set(vec![more(0x292), more(0x294)], 5));
        }
        let limits: Vec<_> = [(1, 0x29E), (2, 0x2A0), (4, 0x2A2), (8, 0x2A4)]
            .into_iter()
            .filter(|(bit, _)| on & bit == 0)
            .map(|(_, at)| set(vec![self.other(at)], 3))
            .collect();
        let pace = if word(&self.settings, 0x18) == 50 {
            10
        } else {
            50
        };
        let store = vec![
            set(vec![two(0x18, pace)], 3),
            set(vec![self.other(0x298)], 3),
        ];
        let mut tests = Vec::new();
        for (name, mut moves) in [
            ("offset", offsets),
            ("flow", flow),
            ("limits", limits),
            ("store", store),
        ] {
            if moves.is_empty() {
                continue;
            }
            moves.push(go(Act::Found, 4));
            if name == "store" {
                moves.push(go(Act::Save, 4));
            }
            tests.push(test(name, moves));
        }
        tests.extend(self.name());
        tests
    }

    pub fn free_preset(&self) -> Option<usize> {
        let controls = aquaero::Settings::from_report(&self.settings)
            .ok()?
            .controls()?;
        let in_slot = |id: u16| {
            controls.outputs.iter().any(|o| o.id == id)
                || (0..12).any(|n| word(&self.settings, 0x20C + 20 * n + 0x10) == id)
        };
        let named = |id: u16| {
            let id = id.to_be_bytes();
            let table = 0x55C..0x59C;
            (7..self.settings.len() - 1)
                .any(|at| !table.contains(&at) && self.settings[at..at + 2] == id)
        };
        (0..32).rev().find(|&n| {
            let id = aquaero::CONTROLLER_PRESET + n as u16;
            !in_slot(id) && !named(id)
        })
    }

    pub fn aquaero_fan(&self) -> Option<usize> {
        let settings = aquaero::Settings::from_report(&self.settings).ok()?;
        let outs = &self.start.outs;
        (0..aquaero::OUTPUT_COUNT).find(|&n| {
            let block = 0x20C + 20 * n;
            self.called(n) == Called::Fan
                && outs.get(n).is_some_and(|t| t.rpm > 0 && t.rpm <= 2_500)
                && settings.regulates_speed(n) == Ok(false)
                && word(&self.settings, block + 6) >= REST
                && word(&self.settings, block + 6) > word(&self.settings, block + 4)
        })
    }

    pub fn free_sensor(&self) -> Option<usize> {
        let controls = aquaero::Settings::from_report(&self.settings)
            .ok()?
            .controls()?;
        let users = controls.software_users();
        let unused = |u: &aquaero::SoftwareUsers| {
            !u.unclear
                && u.slots.is_empty()
                && u.controllers.is_empty()
                && u.virtual_sensors.is_empty()
        };
        users.iter().all(unused).then_some(7)
    }

    fn aquaero(&self) -> Vec<Test> {
        let mut tests = Vec::new();
        if let Some(free) = self.free_preset() {
            let at = 0x55C + 2 * free;
            let mut moves: Vec<_> = [0, 3_500, FULL].map(|l| set(vec![two(at, l)], 4)).into();
            moves.push(go(Act::Found, 4));
            tests.push(test("preset", moves));
            if let Some(n) = self.aquaero_fan() {
                let block = 0x20C + 20 * n;
                let id = aquaero::CONTROLLER_PRESET + free as u16;
                let (least, most) = (
                    word(&self.settings, block + 4),
                    word(&self.settings, block + 6),
                );
                let levels = [FULL, 9_000, 8_000, 7_000, REST];
                let round = levels.iter().chain(levels.iter().rev().skip(1));
                let mut moves: Vec<_> = round
                    .map(|&level| {
                        let above = u32::from(level.clamp(least, most) - least) * 10_000;
                        let part = above.div_ceil(u32::from(most - least)) as u16;
                        set(vec![two(at, part), two(block + 0x10, id)], 20)
                    })
                    .collect();
                moves.push(go(Act::Found, 4));
                tests.push(test("steps", moves));
            }
        }
        if let Some(slot) = self.free_sensor() {
            tests.push(test(
                "sensor",
                vec![
                    go(Act::Sensor { slot, value: 3_000 }, 30),
                    go(Act::Quiet, 330),
                ],
            ));
        }
        tests
    }

    fn stream(&self) -> Vec<Test> {
        if self.stream_rest().is_none() {
            return Vec::new();
        }
        let levels = [100, 90, 80, 70, 60, 70, 80, 90, 100];
        let moves = levels.map(|percent| {
            let byte = fan_power_byte(percent).unwrap_or(u8::MAX);
            set(vec![(FAN_POWER_OFFSET, vec![byte])], 12)
        });
        vec![test("steps", moves.into())]
    }

    fn pump_limits(&self) -> Option<Test> {
        let on = word(&self.settings, 0x320);
        (on & 4 == 0).then(|| {
            test(
                "limits",
                vec![set(vec![self.cooler(0x324)], 3), set(vec![], 2)],
            )
        })
    }

    pub fn stoppable(&self) -> Vec<usize> {
        let lanes = self.lanes();
        let alarm = self.flow_alarm || self.warm_alarm || self.hidden_alarms();
        if self.net != Some(true) || alarm {
            return Vec::new();
        }
        (0..lanes.len())
            .filter(|&n| {
                self.called(n) == Called::Pump
                    && lanes[n].role == Role::Pump
                    && !self.speed_alarm(n)
                    && self.turn(n).is_some_and(|t| t.rpm > 0)
            })
            .collect()
    }
}

pub(crate) fn plan(f: &Facts) -> Vec<Test> {
    if f.unknown().is_some() {
        return Vec::new();
    }
    let whole = |tests: Vec<Option<Test>>| tests.into_iter().flatten().collect();
    match f.product {
        OCTO | QUADRO => {
            let [steps, holds, jumps] = f.levels();
            whole(vec![
                f.drives(),
                f.expiry(),
                f.board().and_then(|_| f.store()),
                f.range(),
                steps,
                holds,
                jumps,
                f.boost(),
                f.sensor_control(),
                f.over(),
                f.name(),
            ])
        }
        D5_NEXT => {
            let offset = (word(&f.settings, 0x320) & 4 == 0)
                .then(|| test("offset", vec![set(vec![f.cooler(0x2D)], 5), set(vec![], 4)]));
            let [steps, holds, jumps] = f.levels();
            whole(vec![
                f.drives(),
                offset,
                f.pump_limits(),
                f.range(),
                f.store(),
                f.water_control(),
                steps,
                holds,
                jumps,
                f.boost(),
            ])
        }
        HIGH_FLOW => f.meter(),
        AQUAERO => f.aquaero(),
        LEAKSHIELD if f.truth => vec![test("feed", vec![go(Act::Truth, 60), go(Act::Quiet, 300)])],
        AQUASTREAM_XT => f.stream(),
        FARBWERK_360 => f.range().into_iter().collect(),
        VISION => vec![test("same", vec![go(Act::Found, 10)])],
        _ => Vec::new(),
    }
}

pub(crate) fn least(f: &Facts) -> (u16, u16) {
    let mut f = f.clone();
    f.net = f.net.or(Some(true));
    let low = f.low();
    let least = |counts: &dyn Fn(usize) -> bool| {
        let lanes = f.lanes().into_iter().enumerate();
        let tested = lanes.filter(|(n, lane)| lane.role != Role::Still && counts(*n));
        let floors = tested.map(|(_, lane)| if low { lane.floor.min(REST) } else { REST });
        floors.min()
    };
    let fans = least(&|n| f.called(n) != Called::Pump);
    let pumps = least(&|n| f.pump(n)).or(fans.map(|fans| fans.max(PUMP_FLOOR)));
    let pumps = pumps.unwrap_or(REST);
    (fans.unwrap_or(pumps), pumps)
}

pub(crate) fn pump_stop(f: &Facts, n: usize) -> Option<Test> {
    if !f.stoppable().contains(&n) {
        return None;
    }
    if f.product == D5_NEXT {
        let at = f.follow_water(n, 0, f.hot()?)?;
        let moves = vec![
            set(vec![f.preset(n, FULL)], 5),
            set(vec![at], 10),
            set(vec![f.preset(n, FULL)], 10),
            set(vec![], 2),
        ];
        return Some(test("pump-stop", moves));
    }
    let lanes = |pumps| Act::Lanes { fans: FULL, pumps };
    let mut moves = f.caught(f.net(Some(n))?);
    moves.extend([go(lanes(0), 10), go(lanes(FULL), 10)]);
    moves.extend(f.let_go());
    Some(test("pump-stop", moves))
}

pub(crate) fn seconds(tests: &[Test]) -> u64 {
    tests
        .iter()
        .flat_map(|t| &t.moves)
        .map(|m| {
            m.hold.as_secs()
                + match m.act {
                    Act::Settings(_) | Act::Found | Act::Names(_) | Act::OldNames => 1,
                    _ => 0,
                }
        })
        .sum()
}

pub(crate) fn expected(f: &Facts, done: &[&str]) -> u64 {
    let mut f = f.clone();
    f.net = f.net.or(Some(true));
    let mut tests = plan(&f);
    tests.retain(|t| !done.contains(&t.name));
    seconds(&tests)
}

pub(crate) fn minutes(f: &Facts) -> u64 {
    match expected(f, &[]) {
        0 => 0,
        time if f.settings.is_empty() => time.div_ceil(60),
        time => (time + if f.board().is_some() { 90 } else { 45 }).div_ceil(60),
    }
}
