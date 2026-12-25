use std::collections::VecDeque;

use super::kind::TIME;
use super::{Block, Graph, Input, Kind, Missing, Rounding};

pub trait World {
    fn value(&self, id: &str) -> Option<f64>;
    fn runs(&self, process: &str) -> bool;
    fn stored(&self, block: u32) -> Option<f64>;
    fn store(&mut self, block: u32, value: f64);
    fn unread(&self, _id: &str) -> bool {
        false
    }
}

#[derive(Debug, Clone, Default)]
struct Memory {
    past: VecDeque<f64>,
    phase: f64,
    held: Option<f64>,
    provisional: Option<Option<f64>>,
    stands_in: bool,
    was_high: bool,
    seconds: f64,
    started: bool,
    seed: u64,
    test: Option<(f64, u32)>,
}

#[derive(Debug, Clone)]
pub struct Runner {
    order: Vec<usize>,
    feeds_out: Vec<bool>,
    unread: Option<String>,
    memories: Vec<Memory>,
    outputs: Vec<f64>,
    missing: Vec<bool>,
    records: Vec<Option<usize>>,
    inputs: Vec<Vec<f64>>,
}

fn high(value: f64) -> bool {
    value > 0.0
}

fn truth(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

fn table_at(points: &[(f64, f64)], x: f64, steps: bool) -> f64 {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(first), Some(last)) = (sorted.first(), sorted.last()) else {
        return f64::NAN;
    };
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= first.0 {
        return first.1;
    }
    if x >= last.0 {
        return last.1;
    }
    if steps {
        return sorted
            .iter()
            .rev()
            .find(|point| point.0 <= x)
            .map_or(first.1, |point| point.1);
    }
    for pair in sorted.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        if x <= right.0 {
            let width = right.0 - left.0;
            if width <= 0.0 {
                return right.1;
            }
            return left.1 + (right.1 - left.1) * (x - left.0) / width;
        }
    }
    last.1
}

fn round_decimal(x: f64, digits: u8, mode: Rounding) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let written = format!("{:.14e}", x.abs());
    let Some((mantissa, exponent)) = written.split_once('e') else {
        return x;
    };
    let (Ok(whole), Ok(exponent)) = (
        mantissa.replace('.', "").parse::<u128>(),
        exponent.parse::<i32>(),
    ) else {
        return x;
    };
    let shift = exponent - 14 + i32::from(digits);
    if shift >= 0 {
        return x;
    }
    let negative = x < 0.0;
    let kept = if -shift > 38 {
        let away = match mode {
            Rounding::Nearest => false,
            Rounding::Down => negative,
            Rounding::Up => !negative,
        };
        u128::from(away)
    } else {
        let divisor = 10u128.pow(shift.unsigned_abs());
        let (quotient, rest) = (whole / divisor, whole % divisor);
        let half = divisor / 2;
        let away = match mode {
            Rounding::Nearest => rest > half || (rest == half && quotient % 2 == 1),
            Rounding::Down => negative && rest > 0,
            Rounding::Up => !negative && rest > 0,
        };
        quotient + u128::from(away)
    };
    let sign = if negative { "-" } else { "" };
    format!("{sign}{kept}e-{digits}").parse().unwrap_or(x)
}

fn middle_third(values: &VecDeque<f64>) -> f64 {
    let mut sorted: Vec<f64> = values.iter().copied().collect();
    sorted.sort_by(f64::total_cmp);
    let keep = (sorted.len() / 3).max(1);
    let skip = (sorted.len() - keep).div_ceil(2);
    let middle = &sorted[skip..skip + keep];
    middle.iter().sum::<f64>() / middle.len() as f64
}

fn slope(values: &VecDeque<f64>) -> f64 {
    let count = values.len();
    if count < 2 {
        return 0.0;
    }
    let mean_x = (count - 1) as f64 / 2.0;
    let mean_y = values.iter().sum::<f64>() / count as f64;
    let (mut above, mut below) = (0.0, 0.0);
    for (index, value) in values.iter().enumerate() {
        let dx = index as f64 - mean_x;
        above += dx * (value - mean_y);
        below += dx * dx;
    }
    above / below
}

fn records(graph: &Graph) -> Vec<Option<usize>> {
    let mut records = vec![None; graph.blocks.len()];
    let kind = |at: usize| &graph.blocks[at].kind;
    let holds = |at: &usize| matches!(kind(*at), Kind::Memory | Kind::Storage);
    for holder in (0..records.len()).filter(holds) {
        let feeds = graph.feeding(Some(holder));
        let mut members: Vec<usize> = (0..records.len())
            .filter(|&at| at != holder && feeds[at] && graph.feeding(Some(at))[holder])
            .collect();
        let has = |wanted: Kind| members.iter().any(|&at| *kind(at) == wanted);
        let fed = |port: usize| {
            let input = graph.blocks[holder].input(port);
            let id = |&at: &usize| graph.blocks[at].id;
            members
                .iter()
                .any(|at| input == Input::From { from: id(at) })
        };
        let known =
            |&at: &usize| matches!(kind(at), Kind::Larger | Kind::Smaller | Kind::Round { .. });
        let one_way = has(Kind::Larger) != has(Kind::Smaller);
        if one_way && fed(0) && !fed(1) && members.iter().all(known) {
            members.push(holder);
            for member in members {
                records[member] = Some(holder);
            }
        }
    }
    records
}

impl Runner {
    pub fn new(graph: &Graph) -> Self {
        Self {
            order: graph.order(),
            feeds_out: graph.feeding(
                graph
                    .blocks
                    .iter()
                    .position(|block| block.kind == Kind::Out),
            ),
            unread: None,
            memories: graph
                .blocks
                .iter()
                .map(|block| Memory {
                    seed: 0x9E37_79B9_7F4A_7C15
                        ^ u64::from(block.id).wrapping_mul(0xD6E8_FEB8_6659_FD93),
                    ..Memory::default()
                })
                .collect(),
            outputs: vec![f64::NAN; graph.blocks.len()],
            missing: vec![false; graph.blocks.len()],
            records: records(graph),
            inputs: graph
                .blocks
                .iter()
                .map(|block| vec![f64::NAN; block.kind.ports().len()])
                .collect(),
        }
    }

    fn wave(kind: &Kind, phase: f64) -> f64 {
        let within = phase.fract();
        match kind {
            Kind::Ramp => phase.min(1.0),
            Kind::Triangle => 1.0 - (2.0 * within - 1.0).abs(),
            Kind::Square => truth(within < 0.5),
            Kind::Sawtooth => within,
            _ => 0.5 + 0.5 * (within * std::f64::consts::TAU).sin(),
        }
    }

    pub fn test(&mut self, graph: &Graph, block: u32) -> bool {
        let Some(index) = graph.blocks.iter().position(|known| known.id == block) else {
            return false;
        };
        let Kind::Source {
            test_value,
            test_seconds,
            ..
        } = graph.blocks[index].kind
        else {
            return false;
        };
        let Some(memory) = self.memories.get_mut(index) else {
            return false;
        };
        memory.test = (test_seconds > 0).then_some((test_value, test_seconds));
        true
    }

    pub fn slept(&mut self, graph: &Graph, grace: f64) {
        let remembered = graph.remembered();
        for ((block, memory), kept) in graph.blocks.iter().zip(&mut self.memories).zip(remembered) {
            if let Kind::Source {
                fallback_seconds, ..
            } = block.kind
                && !kept
            {
                memory.seconds = memory
                    .seconds
                    .max(f64::from(fallback_seconds) - grace - 1.0);
            }
        }
    }

    pub fn outputs(&self) -> &[f64] {
        &self.outputs
    }

    pub fn inputs(&self) -> &[Vec<f64>] {
        &self.inputs
    }

    pub fn missing(&self) -> &[bool] {
        &self.missing
    }

    pub fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    pub fn step(&mut self, graph: &Graph, world: &mut dyn World) -> Option<f64> {
        let mut result = f64::NAN;
        let mut unread = None;
        for (block, memory) in graph.blocks.iter().zip(&mut self.memories) {
            if block.kind == Kind::Storage && memory.held.is_none() {
                memory.held = world.stored(block.id);
            }
        }
        for &index in &self.order {
            let Some(block) = graph.blocks.get(index) else {
                continue;
            };
            let ports = block.kind.ports();
            let source = |block: &Block, port: usize| match block.input(port) {
                Input::Fixed(_) => None,
                Input::From { from } => graph.blocks.iter().position(|other| other.id == from),
            };
            let wired = |port: usize| source(block, port);
            let read = |port: usize, outputs: &[f64]| match block.input(port) {
                Input::Fixed(number) => number,
                Input::From { .. } => wired(port).map_or(f64::NAN, |position| outputs[position]),
            };
            let record = self.records[index];
            let beside = |position: &usize| record.is_none() || self.records[*position] != record;
            let outside: Vec<usize> = (0..graph.blocks.len())
                .filter(|&member| record.is_some() && self.records[member] == record)
                .flat_map(|member| {
                    let block = &graph.blocks[member];
                    (0..block.kind.ports().len()).filter_map(move |port| source(block, port))
                })
                .filter(beside)
                .collect();
            let stands_in = outside.iter().any(|&from| self.memories[from].stands_in);
            if let Some(holder) = record
                && !stands_in
                && self.memories[holder].provisional.take().is_some()
            {
                for (output, member) in self.outputs.iter_mut().zip(&self.records) {
                    if *member == record {
                        *output = f64::NAN;
                    }
                }
            }
            let gone: Vec<bool> = (0..ports.len())
                .map(|port| {
                    wired(port)
                        .filter(beside)
                        .is_some_and(|position| self.missing[position])
                })
                .collect();
            let taken: Vec<f64> = (0..ports.len())
                .map(|port| {
                    if gone[port] {
                        return f64::NAN;
                    }
                    let value = read(port, &self.outputs);
                    match record {
                        Some(holder)
                            if value.is_nan() && !wired(port).is_some_and(|at| beside(&at)) =>
                        {
                            self.memories[holder].held.unwrap_or(f64::NAN)
                        }
                        _ => value,
                    }
                })
                .collect();
            let input = |port: usize| taken.get(port).copied().unwrap_or(f64::NAN);
            let lost = |port: usize| gone.get(port).copied().unwrap_or(false);
            let mut marked = match block.kind {
                _ if record.is_some() => outside.iter().any(|&from| self.missing[from]),
                Kind::Switch if !lost(2) => lost(if high(input(2)) { 1 } else { 0 }),
                _ => gone.contains(&true),
            };
            let memory = &mut self.memories[index];
            let (a, b) = (input(0), input(1));
            let nothing = if record.is_some() { f64::NAN } else { 0.0 };

            let output = match &block.kind {
                Kind::Source {
                    value,
                    fallback_seconds,
                    fallback,
                    missing,
                    ..
                } => {
                    if unread.is_none()
                        && memory.test.is_none()
                        && self.feeds_out.get(index).copied().unwrap_or(false)
                        && !value.is_empty()
                        && world.unread(value)
                    {
                        unread = Some(value.clone());
                    }
                    match world.value(value).filter(|reading| reading.is_finite()) {
                        Some(reading) => {
                            memory.held = Some(reading);
                            memory.seconds = 0.0;
                        }
                        None => memory.seconds += 1.0,
                    }
                    memory.stands_in = false;
                    if let Some((test, left)) = memory.test {
                        memory.test = (left > 1).then_some((test, left - 1));
                        test
                    } else {
                        match memory.held {
                            Some(last) if memory.seconds < f64::from(*fallback_seconds) => last,
                            held if *missing == Missing::NoValue => {
                                marked = true;
                                held.unwrap_or(0.0)
                            }
                            held => {
                                memory.stands_in = held.is_none();
                                *fallback
                            }
                        }
                    }
                }
                Kind::Constant { value } => *value,
                Kind::Process { name } => truth(!name.is_empty() && world.runs(name)),
                Kind::Random { minimum, maximum } => {
                    memory.seed ^= memory.seed << 13;
                    memory.seed ^= memory.seed >> 7;
                    memory.seed ^= memory.seed << 17;
                    let unit = (memory.seed >> 11) as f64 / (1u64 << 53) as f64;
                    let number = minimum + (maximum - minimum).abs() * unit;
                    (number * 1000.0).round() / 1000.0
                }
                Kind::Ramp | Kind::Triangle | Kind::Square | Kind::Sawtooth | Kind::Sine => {
                    let (enable, reset, time) = (input(0), input(1), input(2));
                    if high(reset) || !high(enable) {
                        memory.phase = 0.0;
                        memory.was_high = false;
                        0.0
                    } else if time > 0.0 || block.kind == Kind::Ramp {
                        memory.phase += if time > 0.0 { 1.0 / time } else { 1.0 };
                        Self::wave(&block.kind, memory.phase)
                    } else if block.kind == Kind::Square {
                        memory.was_high = !memory.was_high;
                        truth(memory.was_high)
                    } else {
                        memory.phase += 1.0 / TIME.preset;
                        Self::wave(&block.kind, memory.phase)
                    }
                }
                Kind::Counter => {
                    let (enable, count, reset, time) = (input(0), input(1), input(2), input(3));
                    if high(reset) {
                        memory.seconds = 0.0;
                    } else if high(enable) && high(count) {
                        memory.seconds += 1.0;
                    }
                    (memory.seconds / if time > 0.0 { time } else { 1.0 }).floor()
                }
                Kind::Comment { .. } => f64::NAN,
                Kind::Add => a + b,
                Kind::Subtract => a - b,
                Kind::Multiply => a * b,
                Kind::Divide => a / b,
                Kind::Smaller => a.min(b),
                Kind::Larger => a.max(b),
                Kind::Mean => (a + b) / 2.0,
                Kind::Round { digits, mode } => round_decimal(a, *digits, *mode),
                Kind::Table { points, steps } => table_at(points, a, *steps),
                Kind::Logarithm => a.ln() / b.ln(),
                Kind::Power => a.powf(b),
                Kind::Sin => a.sin(),
                Kind::Cos => a.cos(),
                Kind::Tan => a.tan(),
                Kind::SquareRoot => a.sqrt(),
                Kind::Peak { seconds }
                | Kind::Lowest { seconds }
                | Kind::Average { seconds }
                | Kind::Trend { seconds }
                | Kind::LowPass { seconds, .. } => {
                    if a.is_finite() {
                        memory.past.push_back(a);
                    }
                    let span = match block.kind {
                        Kind::Trend { .. } | Kind::LowPass { .. } => (*seconds).max(1),
                        _ => (*seconds).max(2),
                    };
                    while memory.past.len() > span as usize {
                        memory.past.pop_front();
                    }
                    match &block.kind {
                        _ if memory.past.is_empty() => f64::NAN,
                        Kind::Peak { .. } => memory.past.iter().copied().fold(f64::MIN, f64::max),
                        Kind::Lowest { .. } => memory.past.iter().copied().fold(f64::MAX, f64::min),
                        Kind::Average { .. } => {
                            memory.past.iter().sum::<f64>() / memory.past.len() as f64
                        }
                        Kind::Trend { .. } => slope(&memory.past),
                        _ => {
                            let Kind::LowPass { damping, .. } = &block.kind else {
                                unreachable!("the arm only holds filters");
                            };
                            let middle = middle_third(&memory.past);
                            let share = (1.0 - damping / 100.0).clamp(0.0001, 1.0);
                            let smooth = memory
                                .held
                                .map_or(middle, |before| before + (middle - before) * share);
                            memory.held = Some(smooth);
                            smooth
                        }
                    }
                }
                Kind::Limit { minimum, maximum } => a.max(*minimum).min(*maximum),
                Kind::Rate { rise, fall } => {
                    if a.is_finite() {
                        let next = match memory.held {
                            Some(last) if a > last && *rise > 0.0 => a.min(last + rise),
                            Some(last) if a < last && *fall > 0.0 => a.max(last - fall),
                            _ => a,
                        };
                        memory.held = Some(next);
                    }
                    memory.held.unwrap_or(f64::NAN)
                }
                Kind::Hysteresis { on, off } => {
                    if a.is_finite() {
                        let (reaches_on, reaches_off) = if on >= off {
                            (a >= *on, a <= *off && a < *on)
                        } else {
                            (a <= *on, a >= *off)
                        };
                        if reaches_on {
                            memory.was_high = true;
                        } else if reaches_off {
                            memory.was_high = false;
                        }
                    }
                    truth(memory.was_high)
                }
                Kind::Less => truth(a < b),
                Kind::LessOrEqual => truth(a <= b),
                Kind::Equal => truth(a == b),
                Kind::GreaterOrEqual => truth(a >= b),
                Kind::Greater => truth(a > b),
                Kind::NotEqual => truth(a != b),
                Kind::And => truth(high(a) && high(b)),
                Kind::Or => truth(high(a) || high(b)),
                Kind::Not => truth(!high(a)),
                Kind::Switch => {
                    if high(input(2)) {
                        b
                    } else {
                        a
                    }
                }
                Kind::Memory | Kind::Storage if stands_in => {
                    let shown = memory.provisional.get_or_insert(memory.held);
                    let first = block.kind == Kind::Memory && shown.is_none();
                    if a.is_finite() && (high(b) || first) {
                        *shown = Some(a);
                    }
                    shown.unwrap_or(nothing)
                }
                Kind::Memory => {
                    if a.is_finite() && (high(b) || memory.held.is_none()) {
                        memory.held = Some(a);
                    }
                    memory.held.unwrap_or(nothing)
                }
                Kind::Storage => {
                    if high(input(1)) && a.is_finite() && memory.held != Some(a) {
                        memory.held = Some(a);
                        world.store(block.id, a);
                    }
                    memory.held.unwrap_or(nothing)
                }
                Kind::Trigger => {
                    let now = high(a);
                    let rose = now && !memory.was_high;
                    memory.was_high = now;
                    truth(rose)
                }
                Kind::OnDelay { seconds } => {
                    if high(a) {
                        memory.seconds += 1.0;
                    } else {
                        memory.seconds = 0.0;
                    }
                    truth(high(a) && memory.seconds >= f64::from(*seconds))
                }
                Kind::OffDelay { seconds } => {
                    if high(a) {
                        memory.was_high = true;
                        memory.seconds = 0.0;
                        1.0
                    } else if memory.was_high {
                        memory.seconds += 1.0;
                        if memory.seconds >= f64::from(*seconds) {
                            memory.was_high = false;
                        }
                        truth(memory.was_high)
                    } else {
                        0.0
                    }
                }
                Kind::Out => {
                    result = if marked { f64::NAN } else { a };
                    f64::NAN
                }
            };
            memory.started = true;
            let output = if output.is_finite() || !block.kind.has_output() || record.is_some() {
                output
            } else {
                0.0
            };
            self.inputs[index] = taken;
            self.outputs[index] = output;
            self.missing[index] = marked || output.is_nan() && record.is_some();
        }
        self.unread = unread;
        result.is_finite().then_some(result)
    }
}

#[cfg(test)]
mod tests;
