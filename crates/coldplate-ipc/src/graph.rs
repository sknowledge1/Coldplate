use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf, trn};

mod kind;
mod runner;

pub use kind::{Group, Kind, Missing, Port, Rounding};
pub use runner::{Runner, World};

pub const MOST_BLOCKS: usize = 200;
pub const LONGEST_SPAN: u32 = 3600;
pub const LONGEST_DELAY: u32 = 86_399;
pub const COMMENT_WIDTHS: (f32, f32) = (50.0, 2000.0);
pub const COMMENT_HEIGHTS: (f32, f32) = (30.0, 1000.0);

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Input {
    Fixed(f64),
    From { from: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: u32,
    #[serde(flatten)]
    pub kind: Kind,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Input>,
}

impl Block {
    pub fn new(id: u32, kind: Kind, x: f32, y: f32) -> Self {
        Self {
            id,
            kind,
            x,
            y,
            name: String::new(),
            inputs: Vec::new(),
        }
    }

    pub fn input(&self, index: usize) -> Input {
        self.inputs.get(index).copied().unwrap_or_else(|| {
            Input::Fixed(self.kind.ports().get(index).map_or(0.0, |port| port.preset))
        })
    }

    pub fn set_input(&mut self, index: usize, input: Input) {
        let ports = self.kind.ports();
        if index >= ports.len() {
            return;
        }
        while self.inputs.len() <= index {
            let preset = ports[self.inputs.len()].preset;
            self.inputs.push(Input::Fixed(preset));
        }
        self.inputs[index] = input;
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Graph {
    #[serde(default, skip_serializing_if = "is_default")]
    pub blocks: Vec<Block>,
}

impl Graph {
    pub fn empty() -> Self {
        Self {
            blocks: vec![Block::new(1, Kind::Out, 600.0, 200.0)],
        }
    }

    pub fn free_id(&self) -> u32 {
        self.blocks.iter().map(|block| block.id).max().unwrap_or(0) + 1
    }

    pub fn block(&self, id: u32) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    pub fn block_mut(&mut self, id: u32) -> Option<&mut Block> {
        self.blocks.iter_mut().find(|block| block.id == id)
    }

    pub fn remove(&mut self, id: u32) {
        let Some(position) = self.blocks.iter().position(|block| block.id == id) else {
            return;
        };
        if self.blocks[position].kind == Kind::Out {
            return;
        }
        self.blocks.remove(position);
        for block in &mut self.blocks {
            let ports = block.kind.ports();
            for (index, input) in block.inputs.iter_mut().enumerate() {
                if *input == (Input::From { from: id }) {
                    *input = Input::Fixed(ports.get(index).map_or(0.0, |port| port.preset));
                }
            }
        }
    }

    pub fn same_wiring(&self, other: &Self) -> bool {
        let working = |kind: &Kind| match kind {
            Kind::Source {
                value,
                fallback_seconds,
                fallback,
                missing,
                ..
            } => Kind::Source {
                value: value.clone(),
                fallback_seconds: *fallback_seconds,
                fallback: *fallback,
                test_value: 0.0,
                test_seconds: 0,
                missing: *missing,
            },
            other => other.clone(),
        };
        self.blocks.len() == other.blocks.len()
            && self.blocks.iter().zip(&other.blocks).all(|(a, b)| {
                let ports = a.kind.ports().len();
                a.id == b.id
                    && working(&a.kind) == working(&b.kind)
                    && (0..ports).all(|port| a.input(port) == b.input(port))
            })
    }

    pub fn problem(&self) -> Option<String> {
        if self.blocks.len() > MOST_BLOCKS {
            return Some(trn(
                "There can be at most {n} block.",
                "There can be at most {n} blocks.",
                MOST_BLOCKS,
                &[],
            ));
        }
        let outs = self
            .blocks
            .iter()
            .filter(|block| block.kind == Kind::Out)
            .count();
        if outs != 1 {
            return Some(tr("A graph has exactly one output block."));
        }
        for (index, block) in self.blocks.iter().enumerate() {
            if self.blocks[..index]
                .iter()
                .any(|other| other.id == block.id)
            {
                return Some(trf("Two blocks have the ID {0}.", &[&block.id]));
            }
            if !block.x.is_finite() || !block.y.is_finite() {
                return Some(tr("A block is nowhere on the canvas."));
            }
            if block.inputs.len() > block.kind.ports().len() {
                // i18n: {0} is the title of a kind of block, such as "Addition"
                return Some(trf(
                    "{0} has more inputs than it can take.",
                    &[&block.kind.title()],
                ));
            }
            for input in &block.inputs {
                match input {
                    Input::Fixed(number) if !number.is_finite() => {
                        // i18n: {0} is the title of a kind of block, such as "Addition"
                        return Some(trf(
                            "An input of {0} is not a number.",
                            &[&block.kind.title()],
                        ));
                    }
                    Input::From { from } => {
                        let wired = self
                            .block(*from)
                            .is_some_and(|source| source.kind.has_output());
                        if !wired {
                            // i18n: {0} is the title of a kind of block, such as "Addition"
                            return Some(trf(
                                "An input of {0} is wired to a block that is not there.",
                                &[&block.kind.title()],
                            ));
                        }
                    }
                    Input::Fixed(_) => {}
                }
            }
            let sane = match &block.kind {
                Kind::Peak { seconds }
                | Kind::Lowest { seconds }
                | Kind::Average { seconds }
                | Kind::Trend { seconds } => (1..=LONGEST_SPAN).contains(seconds),
                Kind::LowPass { seconds, damping } => {
                    (1..=LONGEST_SPAN).contains(seconds) && damping.is_finite() && *damping >= 0.0
                }
                Kind::Random { minimum, maximum } | Kind::Limit { minimum, maximum } => {
                    minimum.is_finite() && maximum.is_finite()
                }
                Kind::Rate { rise, fall } => {
                    rise.is_finite() && fall.is_finite() && *rise >= 0.0 && *fall >= 0.0
                }
                Kind::Hysteresis { on, off } => on.is_finite() && off.is_finite(),
                Kind::Constant { value } => value.is_finite(),
                Kind::Table { points, .. } => {
                    !points.is_empty()
                        && points.len() <= 64
                        && points.iter().all(|(x, y)| x.is_finite() && y.is_finite())
                }
                Kind::Round { digits, .. } => *digits <= 6,
                Kind::OnDelay { seconds } | Kind::OffDelay { seconds } => *seconds <= LONGEST_DELAY,
                Kind::Comment {
                    text,
                    width,
                    height,
                } => text.len() <= 2000 && width.is_finite() && height.is_finite(),
                Kind::Source {
                    value,
                    test_value,
                    test_seconds,
                    ..
                } => value.len() <= 200 && test_value.is_finite() && *test_seconds <= LONGEST_SPAN,
                Kind::Process { name } => name.len() <= 200,
                _ => true,
            };
            if !sane {
                // i18n: {0} is the title of a kind of block, such as "Addition"
                return Some(trf("{0} is not set up sensibly.", &[&block.kind.title()]));
            }
        }
        None
    }

    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().filter_map(|block| match &block.kind {
            Kind::Source { value, .. } if !value.is_empty() => Some(value.as_str()),
            _ => None,
        })
    }

    pub fn remembered(&self) -> Vec<bool> {
        let mut remembered = vec![false; self.blocks.len()];
        for (index, block) in self.blocks.iter().enumerate() {
            if matches!(block.kind, Kind::Memory | Kind::Storage) {
                for (kept, feeds) in remembered.iter_mut().zip(self.feeding(Some(index))) {
                    *kept |= feeds;
                }
            }
        }
        remembered
    }

    fn feeding(&self, start: Option<usize>) -> Vec<bool> {
        let mut feeds = vec![false; self.blocks.len()];
        let mut next: Vec<usize> = start.into_iter().collect();
        while let Some(index) = next.pop() {
            if std::mem::replace(&mut feeds[index], true) {
                continue;
            }
            let block = &self.blocks[index];
            for port in 0..block.kind.ports().len() {
                if let Input::From { from } = block.input(port)
                    && let Some(position) = self.blocks.iter().position(|other| other.id == from)
                {
                    next.push(position);
                }
            }
        }
        feeds
    }

    fn order(&self) -> Vec<usize> {
        let count = self.blocks.len();
        let position = |id: u32| self.blocks.iter().position(|block| block.id == id);
        let mut waiting: Vec<usize> = self
            .blocks
            .iter()
            .map(|block| {
                block
                    .inputs
                    .iter()
                    .filter(
                        |input| matches!(input, Input::From { from } if position(*from).is_some()),
                    )
                    .count()
            })
            .collect();
        let mut done = vec![false; count];
        let mut order = Vec::with_capacity(count);
        while order.len() < count {
            let next = (0..count)
                .find(|&index| !done[index] && waiting[index] == 0)
                .or_else(|| (0..count).find(|&index| !done[index]));
            let Some(next) = next else {
                break;
            };
            done[next] = true;
            order.push(next);
            let id = self.blocks[next].id;
            for (index, block) in self.blocks.iter().enumerate() {
                if done[index] {
                    continue;
                }
                let wires = block
                    .inputs
                    .iter()
                    .filter(|input| **input == Input::From { from: id })
                    .count();
                waiting[index] = waiting[index].saturating_sub(wires);
            }
        }
        order
    }
}
