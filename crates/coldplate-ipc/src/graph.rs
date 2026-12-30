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
#[serde(from = "StoredBlock", into = "StoredBlock")]
pub struct Block {
    pub id: u32,
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    pub name: String,
    pub inputs: Vec<Input>,
}

#[derive(Serialize, Deserialize)]
struct StoredBlock {
    id: u32,
    #[serde(flatten)]
    kind: Kind,
    #[serde(default)]
    x: f32,
    #[serde(default)]
    y: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    // Up to 0.11.1 the program of a process block was its `name` too, and one
    // with a title could not be saved. Its title therefore has a word of its own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    inputs: Vec<Input>,
}

impl From<Block> for StoredBlock {
    fn from(block: Block) -> Self {
        let (name, title) = match block.kind {
            Kind::Process { .. } => (String::new(), block.name),
            _ => (block.name, String::new()),
        };
        Self {
            id: block.id,
            kind: block.kind,
            x: block.x,
            y: block.y,
            name,
            title,
            inputs: block.inputs,
        }
    }
}

impl From<StoredBlock> for Block {
    fn from(stored: StoredBlock) -> Self {
        let (mut kind, mut name) = (stored.kind, stored.name);
        if let Kind::Process { name: program } = &mut kind {
            if program.is_empty() && stored.title.is_empty() {
                *program = name;
            }
            name = stored.title;
        }
        Self {
            id: stored.id,
            kind,
            x: stored.x,
            y: stored.y,
            name,
            inputs: stored.inputs,
        }
    }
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
            blocks: vec![Block::new(1, Kind::Out, 400.0, 200.0)],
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Unit;
    use crate::play::{OutputAction, VirtualSensor};

    #[test]
    fn a_process_block_keeps_its_program_and_its_title() {
        for (program, title) in [
            ("firefox", ""),
            ("firefox", "Browser"),
            ("", "Browser"),
            ("", ""),
        ] {
            let kind = Kind::Process {
                name: program.to_string(),
            };
            let mut block = Block::new(2, kind, 1.0, 2.0);
            block.name = title.to_string();
            let text = serde_json::to_string(&block).unwrap();
            assert!(!text.contains("\"name\""), "{text}");
            assert_eq!(serde_json::from_str::<Block>(&text).unwrap(), block);
        }
    }

    #[test]
    fn a_program_goes_through_an_exported_sensor_and_action() {
        let kind = Kind::Process {
            name: "firefox".to_string(),
        };
        let mut block = Block::new(2, kind, 1.0, 2.0);
        block.name = "Browser".to_string();
        let mut graph = Graph::empty();
        graph.blocks.push(block);
        let sensor = VirtualSensor {
            id: "a".to_string(),
            name: "Runs".to_string(),
            active: true,
            unit: Unit::default(),
            keep: false,
            graph: graph.clone(),
        };
        let file = serde_json::to_value(&sensor).unwrap().to_string();
        assert_eq!(
            serde_json::from_str::<VirtualSensor>(&file).unwrap(),
            sensor
        );
        let mut action: OutputAction = serde_json::from_str(r#"{"name": "Tell"}"#).unwrap();
        action.graph = graph;
        let file = serde_json::to_value(&action).unwrap().to_string();
        assert_eq!(serde_json::from_str::<OutputAction>(&file).unwrap(), action);
    }

    #[test]
    fn blocks_from_older_files_still_open() {
        let read = |text: &str| serde_json::from_str::<Block>(text).unwrap();
        let program = |name: &str| Kind::Process {
            name: name.to_string(),
        };
        let empty = read(r#"{"id": 2, "kind": "process", "name": "", "x": 1.0}"#);
        assert_eq!(empty, Block::new(2, program(""), 1.0, 0.0));
        let exported = read(r#"{"id": 2, "kind": "process", "name": "firefox"}"#);
        assert_eq!(exported, Block::new(2, program("firefox"), 0.0, 0.0));
        let titled = read(r#"{"id": 2, "kind": "constant", "value": 3.0, "name": "Limit"}"#);
        assert_eq!(titled.name, "Limit");
    }
}
