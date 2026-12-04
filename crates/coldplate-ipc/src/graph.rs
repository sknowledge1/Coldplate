use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::i18n::{tr, tr_static, trc_static, trf, trn};

pub const MOST_BLOCKS: usize = 200;
pub const LONGEST_SPAN: u32 = 3600;

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Input {
    Fixed(f64),
    From { from: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Missing {
    #[default]
    Fallback,
    NoValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rounding {
    #[default]
    Nearest,
    Down,
    Up,
}

fn ten() -> u32 {
    10
}

fn two() -> u32 {
    2
}

fn is_hundred(value: &f64) -> bool {
    *value == 100.0
}

fn is_two(value: &u32) -> bool {
    *value == 2
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Kind {
    Source {
        #[serde(default)]
        value: String,
        #[serde(default = "ten")]
        fallback_seconds: u32,
        #[serde(default = "hundred")]
        fallback: f64,
        #[serde(default = "hundred", skip_serializing_if = "is_hundred")]
        test_value: f64,
        #[serde(default = "two", skip_serializing_if = "is_two")]
        test_seconds: u32,
        #[serde(default, skip_serializing_if = "is_default")]
        missing: Missing,
    },
    Constant {
        #[serde(default)]
        value: f64,
    },
    Process {
        #[serde(default)]
        name: String,
    },
    Random {
        #[serde(default)]
        minimum: f64,
        #[serde(default = "hundred")]
        maximum: f64,
    },
    Ramp,
    Triangle,
    Square,
    Sawtooth,
    Sine,
    Counter,
    Comment {
        #[serde(default)]
        text: String,
        #[serde(default = "comment_width")]
        width: f32,
        #[serde(default = "comment_height")]
        height: f32,
    },

    Add,
    Subtract,
    Multiply,
    Divide,
    Smaller,
    Larger,
    Mean,
    Round {
        #[serde(default)]
        digits: u8,
        #[serde(default)]
        mode: Rounding,
    },
    Table {
        #[serde(default = "table")]
        points: Vec<(f64, f64)>,
        #[serde(default, skip_serializing_if = "is_default")]
        steps: bool,
    },
    Logarithm,
    Power,
    Sin,
    Cos,
    Tan,
    SquareRoot,

    Peak {
        #[serde(default = "ten")]
        seconds: u32,
    },
    Lowest {
        #[serde(default = "ten")]
        seconds: u32,
    },
    Average {
        #[serde(default = "ten")]
        seconds: u32,
    },
    LowPass {
        #[serde(default = "ten")]
        seconds: u32,
        #[serde(default = "damping")]
        damping: f64,
    },
    Trend {
        #[serde(default = "ten")]
        seconds: u32,
    },
    Limit {
        #[serde(default = "minus_hundred")]
        minimum: f64,
        #[serde(default = "hundred")]
        maximum: f64,
    },
    Rate {
        #[serde(default = "one_per_second")]
        rise: f64,
        #[serde(default = "one_per_second")]
        fall: f64,
    },

    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
    NotEqual,
    Hysteresis {
        #[serde(default = "sixty")]
        on: f64,
        #[serde(default = "fifty")]
        off: f64,
    },
    And,
    Or,
    Not,
    Switch,
    Memory,
    Trigger,
    Storage,
    OnDelay {
        #[serde(default = "one")]
        seconds: u32,
    },
    OffDelay {
        #[serde(default = "one")]
        seconds: u32,
    },

    Out,
}

fn one() -> u32 {
    1
}

fn hundred() -> f64 {
    100.0
}

fn minus_hundred() -> f64 {
    -100.0
}

fn one_per_second() -> f64 {
    1.0
}

fn sixty() -> f64 {
    60.0
}

fn fifty() -> f64 {
    50.0
}

fn damping() -> f64 {
    25.0
}

fn comment_width() -> f32 {
    180.0
}

fn comment_height() -> f32 {
    60.0
}

fn table() -> Vec<(f64, f64)> {
    vec![(-100.0, -100.0), (100.0, 100.0)]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Sources,
    Functions,
    Filters,
    Logic,
    Output,
}

impl Group {
    pub const LISTED: [Self; 4] = [Self::Sources, Self::Functions, Self::Filters, Self::Logic];

    pub fn name(self) -> &'static str {
        match self {
            Self::Sources => tr_static("Sources"),
            Self::Functions => tr_static("Functions"),
            Self::Filters => tr_static("Filters"),
            Self::Logic => tr_static("Logic"),
            Self::Output => trc_static("graph", "Output"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Port {
    pub label: &'static str,
    pub preset: f64,
    pub unit: &'static str,
}

const fn port(label: &'static str, preset: f64) -> Port {
    Port {
        label,
        preset,
        unit: "",
    }
}

const TIME: Port = Port {
    label: "T",
    preset: 10.0,
    unit: "s",
};
const ENABLE: Port = port("EN", 1.0);
const RESET: Port = port("RES", 0.0);
const A: Port = port("A", 0.0);
const B: Port = port("B", 0.0);

impl Kind {
    pub fn source(value: impl Into<String>) -> Self {
        Self::Source {
            value: value.into(),
            fallback_seconds: ten(),
            fallback: hundred(),
            test_value: hundred(),
            test_seconds: two(),
            missing: Missing::Fallback,
        }
    }

    pub fn catalogue() -> Vec<Self> {
        vec![
            Self::source(""),
            Self::Constant { value: 0.0 },
            Self::Process {
                name: String::new(),
            },
            Self::Random {
                minimum: 0.0,
                maximum: 100.0,
            },
            Self::Ramp,
            Self::Triangle,
            Self::Square,
            Self::Sawtooth,
            Self::Sine,
            Self::Counter,
            Self::Comment {
                // i18n: what a new comment block says until it is written
                text: tr("Text"),
                width: comment_width(),
                height: comment_height(),
            },
            Self::Add,
            Self::Subtract,
            Self::Multiply,
            Self::Divide,
            Self::Smaller,
            Self::Larger,
            Self::Mean,
            Self::Round {
                digits: 0,
                mode: Rounding::Nearest,
            },
            Self::Table {
                points: table(),
                steps: false,
            },
            Self::Logarithm,
            Self::Power,
            Self::Sin,
            Self::Cos,
            Self::Tan,
            Self::SquareRoot,
            Self::Peak { seconds: 10 },
            Self::Lowest { seconds: 10 },
            Self::Average { seconds: 10 },
            Self::LowPass {
                seconds: 10,
                damping: damping(),
            },
            Self::Trend { seconds: 10 },
            Self::Limit {
                minimum: -100.0,
                maximum: 100.0,
            },
            Self::Rate {
                rise: one_per_second(),
                fall: one_per_second(),
            },
            Self::Less,
            Self::LessOrEqual,
            Self::Equal,
            Self::GreaterOrEqual,
            Self::Greater,
            Self::NotEqual,
            Self::Hysteresis {
                on: sixty(),
                off: fifty(),
            },
            Self::And,
            Self::Or,
            Self::Not,
            Self::Switch,
            Self::Memory,
            Self::Trigger,
            Self::Storage,
            Self::OnDelay { seconds: 1 },
            Self::OffDelay { seconds: 1 },
        ]
    }

    pub fn group(&self) -> Group {
        match self {
            Self::Source { .. }
            | Self::Constant { .. }
            | Self::Process { .. }
            | Self::Random { .. }
            | Self::Ramp
            | Self::Triangle
            | Self::Square
            | Self::Sawtooth
            | Self::Sine
            | Self::Counter
            | Self::Comment { .. } => Group::Sources,
            Self::Add
            | Self::Subtract
            | Self::Multiply
            | Self::Divide
            | Self::Smaller
            | Self::Larger
            | Self::Mean
            | Self::Round { .. }
            | Self::Table { .. }
            | Self::Logarithm
            | Self::Power
            | Self::Sin
            | Self::Cos
            | Self::Tan
            | Self::SquareRoot => Group::Functions,
            Self::Peak { .. }
            | Self::Lowest { .. }
            | Self::Average { .. }
            | Self::LowPass { .. }
            | Self::Trend { .. }
            | Self::Limit { .. }
            | Self::Rate { .. } => Group::Filters,
            Self::Less
            | Self::LessOrEqual
            | Self::Equal
            | Self::GreaterOrEqual
            | Self::Greater
            | Self::NotEqual
            | Self::Hysteresis { .. }
            | Self::And
            | Self::Or
            | Self::Not
            | Self::Switch
            | Self::Memory
            | Self::Trigger
            | Self::Storage
            | Self::OnDelay { .. }
            | Self::OffDelay { .. } => Group::Logic,
            Self::Out => Group::Output,
        }
    }

    pub fn symbol(&self) -> &'static str {
        match self {
            // i18n: the head of a block that brings a value into a graph; keep it short
            Self::Source { .. } | Self::Constant { .. } => tr_static("In"),
            Self::Process { .. } => "X=app()",
            Self::Random { .. } => "X=rand()",
            Self::Ramp => "X=R(lin)",
            Self::Triangle => "X=R(tri)",
            Self::Square => "X=R(rect)",
            Self::Sawtooth => "X=R(saw)",
            Self::Sine => "X=R(sin)",
            Self::Counter => "X=CNT",
            Self::Comment { .. } => "",
            Self::Add => "X=A+B",
            Self::Subtract => "X=A-B",
            Self::Multiply => "X=A*B",
            Self::Divide => "X=A/B",
            Self::Smaller => "X=min{A,B}",
            Self::Larger => "X=max{A,B}",
            Self::Mean => "X=avg{A,B}",
            Self::Round { .. } => "X=round(A)",
            Self::Table { .. } => "X=curve(A)",
            Self::Logarithm => "X=log{A,B}",
            Self::Power => "X=pow{A^B}",
            Self::Sin => "X=sin(A)",
            Self::Cos => "X=cos(A)",
            Self::Tan => "X=tan(A)",
            Self::SquareRoot => "X=sqrt(A)",
            Self::Peak { .. } => "X=peak(t)",
            Self::Lowest { .. } => "X=min(t)",
            Self::Average { .. } => "X=avg(t)",
            Self::LowPass { .. } => "X=lp(t)",
            Self::Trend { .. } => "X=trend",
            Self::Limit { .. } => "X=lim(min,max)",
            Self::Rate { .. } => "X=rate(A)",
            Self::Less => "X=(A<B)",
            Self::LessOrEqual => "X=(A≤B)",
            Self::Equal => "X=(A=B)",
            Self::GreaterOrEqual => "X=(A≥B)",
            Self::Greater => "X=(A>B)",
            Self::NotEqual => "X=(A≠B)",
            Self::Hysteresis { .. } => "X=hyst(A)",
            Self::And => "X=A&B",
            Self::Or => "X=A||B",
            Self::Not => "X=!A",
            Self::Switch => "X=switch{A,B}",
            Self::Memory => "X=sh(A)",
            Self::Trigger => "X=trig(A)",
            Self::Storage => "X=mem(A)",
            Self::OnDelay { .. } => "X=t(-A)",
            Self::OffDelay { .. } => "X=t(+A)",
            // i18n: the head of the block that takes the result of a graph; keep it short
            Self::Out => tr_static("Out"),
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Self::Source { .. } => tr_static("Data source"),
            Self::Constant { .. } => tr_static("Constant"),
            Self::Process { .. } => tr_static("Process"),
            Self::Random { .. } => tr_static("Random number"),
            Self::Ramp => tr_static("Ramp"),
            Self::Triangle => tr_static("Triangle wave"),
            Self::Square => tr_static("Square wave"),
            Self::Sawtooth => tr_static("Sawtooth wave"),
            Self::Sine => tr_static("Sine wave"),
            Self::Counter => tr_static("Counter"),
            Self::Comment { .. } => tr_static("Comment"),
            Self::Add => tr_static("Addition"),
            Self::Subtract => tr_static("Subtraction"),
            Self::Multiply => tr_static("Multiplication"),
            Self::Divide => tr_static("Division"),
            Self::Smaller | Self::Lowest { .. } => tr_static("Minimum"),
            Self::Larger => tr_static("Maximum"),
            Self::Mean | Self::Average { .. } => tr_static("Average"),
            // i18n: a kind of block: it rounds a number
            Self::Round { .. } => tr_static("Round"),
            // i18n: a kind of block: it looks a number up in a table of points
            Self::Table { .. } => tr_static("Table"),
            Self::Logarithm => tr_static("Logarithm"),
            // i18n: a kind of block: A to the power of B
            Self::Power => tr_static("Power"),
            // i18n: a kind of block: the sine of an angle
            Self::Sin => tr_static("Sine"),
            Self::Cos => tr_static("Cosine"),
            Self::Tan => tr_static("Tangent"),
            Self::SquareRoot => tr_static("Square root"),
            // i18n: a kind of block: the highest value of the last seconds
            Self::Peak { .. } => tr_static("Peak"),
            Self::LowPass { .. } => tr_static("Low pass filter"),
            Self::Trend { .. } => tr_static("Trend"),
            Self::Limit { .. } => tr_static("Limiter"),
            // i18n: a kind of block: it lets its output rise and fall only so fast
            Self::Rate { .. } => tr_static("Rate limit"),
            // i18n: a kind of block: whether A is less than B
            Self::Less => tr_static("Less"),
            Self::LessOrEqual => tr_static("Less or equal"),
            // i18n: a kind of block: whether A equals B
            Self::Equal => tr_static("Equal"),
            Self::GreaterOrEqual => tr_static("Greater or equal"),
            // i18n: a kind of block: whether A is greater than B
            Self::Greater => tr_static("Greater"),
            Self::NotEqual => tr_static("Not equal"),
            // i18n: a kind of block: it switches on at one threshold and off at another
            Self::Hysteresis { .. } => tr_static("Hysteresis"),
            // i18n: a kind of block: the logical and
            Self::And => tr_static("And"),
            // i18n: a kind of block: the logical or
            Self::Or => tr_static("Or"),
            // i18n: a kind of block: the logical not
            Self::Not => tr_static("Not"),
            // i18n: a kind of block: it passes on one of two inputs
            Self::Switch => tr_static("Switch"),
            // i18n: a kind of block: it keeps the number it took last
            Self::Memory => tr_static("Memory"),
            // i18n: a kind of block: it gives 1 for a second when its input rises
            Self::Trigger => tr_static("Trigger"),
            Self::Storage => tr_static("Lasting memory"),
            Self::OnDelay { .. } => tr_static("On delay"),
            Self::OffDelay { .. } => tr_static("Off delay"),
            // i18n: a kind of block: the one that takes the result of a graph
            Self::Out => trc_static("graph", "Output"),
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::Source { .. } => tr_static("A value from a device or from this computer."),
            Self::Constant { .. } => tr_static("A number you type in."),
            Self::Process { .. } => {
                tr_static("1 while a program of the given name runs, otherwise 0.")
            }
            Self::Random { .. } => tr_static(
                "A new number each second, somewhere between the two limits, with three decimals.",
            ),
            Self::Ramp => tr_static(
                "Climbs in a straight line from 0 to 1, taking T seconds, and stays at 1. Runs while EN is above 0; otherwise, and while RES is above 0, it gives 0 and starts over.",
            ),
            Self::Triangle => tr_static(
                "Goes up to 1 and back down to 0 again and again, one round every T seconds. Runs while EN is above 0; otherwise, and while RES is above 0, it gives 0 and starts over.",
            ),
            Self::Square => tr_static(
                "Jumps between 0 and 1, one round every T seconds. Runs while EN is above 0; otherwise, and while RES is above 0, it gives 0 and starts over.",
            ),
            Self::Sawtooth => tr_static(
                "Climbs from 0 to 1 and drops back, one round every T seconds. Runs while EN is above 0; otherwise, and while RES is above 0, it gives 0 and starts over.",
            ),
            Self::Sine => tr_static(
                "Swings smoothly between 0 and 1, one round every T seconds. Runs while EN is above 0; otherwise, and while RES is above 0, it gives 0 and starts over.",
            ),
            Self::Counter => tr_static(
                "Counts up by one for every T seconds that CNT has been above 0 while EN was. RES above 0 sets it back to 0.",
            ),
            Self::Comment { .. } => {
                tr_static("A note for whoever reads the graph. It works nothing out.")
            }
            Self::Add => tr_static("A plus B."),
            Self::Subtract => tr_static("A minus B."),
            Self::Multiply => tr_static("A times B."),
            Self::Divide => tr_static("A divided by B; 0 when B is 0."),
            Self::Smaller => tr_static("Whichever of A and B is lower."),
            Self::Larger => tr_static("Whichever of A and B is higher."),
            Self::Mean => tr_static("The value halfway between A and B."),
            Self::Round { .. } => tr_static(
                "The input with only so many decimal places kept. To the nearest, a number exactly halfway goes to the even neighbour: 2.5 gives 2, 3.5 gives 4.",
            ),
            Self::Table { .. } => tr_static(
                "Looks the input up in a table of points. Between points it reads off a straight line, or, set to steps, keeps the output of the point below.",
            ),
            Self::Logarithm => {
                tr_static("The logarithm of A to the base B; 0 where there is none.")
            }
            Self::Power => tr_static("A to the power of B."),
            Self::Sin => tr_static("The sine of A; A is an angle in radians."),
            Self::Cos => tr_static("The cosine of A; A is an angle in radians."),
            Self::Tan => tr_static("The tangent of A; A is an angle in radians."),
            Self::SquareRoot => tr_static("The square root of A; 0 for a number below 0."),
            Self::Peak { .. } => {
                tr_static("The highest the input has been in the chosen stretch of time.")
            }
            Self::Lowest { .. } => {
                tr_static("The lowest the input has been in the chosen stretch of time.")
            }
            Self::Average { .. } => {
                tr_static("The mean of the input over the chosen stretch of time.")
            }
            Self::LowPass { .. } => tr_static(
                "Irons out spikes: of the readings in the stretch of time, the middle third is averaged, so single outliers never get through. Damping, from 0 to 100, then slows the result down further.",
            ),
            Self::Trend { .. } => tr_static(
                "How fast the input rises or falls, per second, judged over the chosen stretch of time.",
            ),
            Self::Limit { .. } => tr_static(
                "The input, held between a lower and an upper limit. Should the lower limit be above the upper one, the upper one wins.",
            ),
            Self::Rate { .. } => tr_static(
                "Follows the input, but each second rises at most by the rise and falls at most by the fall. A rise or fall of 0 follows at once that way. The first value is taken whole.",
            ),
            Self::Less => tr_static("1 when A is below B, otherwise 0."),
            Self::LessOrEqual => tr_static("1 when A is below B or the same, otherwise 0."),
            Self::Equal => tr_static("1 when A and B are the same, otherwise 0."),
            Self::GreaterOrEqual => tr_static("1 when A is above B or the same, otherwise 0."),
            Self::Greater => tr_static("1 when A is above B, otherwise 0."),
            Self::NotEqual => tr_static("1 when A and B differ, otherwise 0."),
            Self::Hysteresis { .. } => tr_static(
                "Turns 1 once A reaches the on threshold and back to 0 once it reaches the off threshold; in between it keeps what it gave. With the on threshold below the off threshold, it works the other way round. It starts at 0.",
            ),
            Self::And => tr_static("1 when A and B are both above 0, otherwise 0."),
            Self::Or => tr_static("1 when at least one of A and B is above 0, otherwise 0."),
            Self::Not => tr_static("0 when A is above 0, otherwise 1."),
            Self::Switch => {
                tr_static("Passes A on while S is 0 or below, and B while S is above 0.")
            }
            Self::Memory => tr_static(
                "Takes A in at the start and while S is above 0, and keeps giving out what it took last.",
            ),
            Self::Trigger => tr_static("Gives 1 for one second each time A rises above 0."),
            Self::Storage => tr_static(
                "Takes A in while S is above 0 and keeps giving out what it took last, also after the computer was restarted.",
            ),
            Self::OnDelay { .. } => tr_static(
                "Follows the input above 0 once it has been there for the set number of seconds, counting the second it rose.",
            ),
            Self::OffDelay { .. } => tr_static(
                "Follows the input back to 0 once it has been there for the set number of seconds, counting the second it fell.",
            ),
            Self::Out => tr_static("What arrives here is the result of the graph."),
        }
    }

    pub fn ports(&self) -> &'static [Port] {
        const GENERATOR: [Port; 3] = [ENABLE, RESET, TIME];
        const COUNTER: [Port; 4] = [ENABLE, port("CNT", 1.0), RESET, TIME];
        const TWO: [Port; 2] = [A, B];
        const ONE: [Port; 1] = [A];
        const LOGARITHM: [Port; 2] = [A, port("B", std::f64::consts::E)];
        const POWER: [Port; 2] = [A, port("B", 2.0)];
        const SWITCH: [Port; 3] = [A, B, port("S", 0.0)];
        const HOLD: [Port; 2] = [A, port("S", 0.0)];
        match self {
            Self::Source { .. }
            | Self::Constant { .. }
            | Self::Process { .. }
            | Self::Random { .. }
            | Self::Comment { .. } => &[],
            Self::Ramp | Self::Triangle | Self::Square | Self::Sawtooth | Self::Sine => &GENERATOR,
            Self::Counter => &COUNTER,
            Self::Add
            | Self::Subtract
            | Self::Multiply
            | Self::Divide
            | Self::Smaller
            | Self::Larger
            | Self::Mean
            | Self::Less
            | Self::LessOrEqual
            | Self::Equal
            | Self::GreaterOrEqual
            | Self::Greater
            | Self::NotEqual
            | Self::And
            | Self::Or => &TWO,
            Self::Logarithm => &LOGARITHM,
            Self::Power => &POWER,
            Self::Round { .. }
            | Self::Table { .. }
            | Self::Sin
            | Self::Cos
            | Self::Tan
            | Self::SquareRoot
            | Self::Peak { .. }
            | Self::Lowest { .. }
            | Self::Average { .. }
            | Self::LowPass { .. }
            | Self::Trend { .. }
            | Self::Limit { .. }
            | Self::Rate { .. }
            | Self::Hysteresis { .. }
            | Self::Not
            | Self::Trigger
            | Self::OnDelay { .. }
            | Self::OffDelay { .. }
            | Self::Out => &ONE,
            Self::Switch => &SWITCH,
            Self::Memory | Self::Storage => &HOLD,
        }
    }

    pub fn has_output(&self) -> bool {
        !matches!(self, Self::Comment { .. } | Self::Out)
    }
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
                Kind::OnDelay { seconds } | Kind::OffDelay { seconds } => *seconds <= LONGEST_SPAN,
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

    fn feeding_out(&self) -> Vec<bool> {
        let mut feeds = vec![false; self.blocks.len()];
        let mut next: Vec<usize> = self
            .blocks
            .iter()
            .position(|block| block.kind == Kind::Out)
            .into_iter()
            .collect();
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

impl Runner {
    pub fn new(graph: &Graph) -> Self {
        Self {
            order: graph.order(),
            feeds_out: graph.feeding_out(),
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
        for &index in &self.order {
            let Some(block) = graph.blocks.get(index) else {
                continue;
            };
            let ports = block.kind.ports();
            let wired = |port: usize| match block.input(port) {
                Input::Fixed(_) => None,
                Input::From { from } => graph.blocks.iter().position(|other| other.id == from),
            };
            let read = |port: usize, outputs: &[f64]| match block.input(port) {
                Input::Fixed(number) => number,
                Input::From { .. } => wired(port).map_or(f64::NAN, |position| outputs[position]),
            };
            let gone: Vec<bool> = (0..ports.len())
                .map(|port| wired(port).is_some_and(|position| self.missing[position]))
                .collect();
            let taken: Vec<f64> = (0..ports.len())
                .map(|port| {
                    if gone[port] {
                        f64::NAN
                    } else {
                        read(port, &self.outputs)
                    }
                })
                .collect();
            let input = |port: usize| taken.get(port).copied().unwrap_or(f64::NAN);
            let lost = |port: usize| gone.get(port).copied().unwrap_or(false);
            let mut marked = match block.kind {
                Kind::Switch if !lost(2) => lost(if high(input(2)) { 1 } else { 0 }),
                _ => gone.contains(&true),
            };
            let memory = &mut self.memories[index];
            let (a, b) = (input(0), input(1));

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
                            _ => *fallback,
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
                Kind::Memory => {
                    if a.is_finite() && (high(b) || memory.held.is_none()) {
                        memory.held = Some(a);
                    }
                    memory.held.unwrap_or(0.0)
                }
                Kind::Storage => {
                    if memory.held.is_none() {
                        memory.held = world.stored(block.id);
                    }
                    if high(input(1)) && a.is_finite() && memory.held != Some(a) {
                        memory.held = Some(a);
                        world.store(block.id, a);
                    }
                    memory.held.unwrap_or(0.0)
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
            let output = if output.is_finite() || !block.kind.has_output() {
                output
            } else {
                0.0
            };
            self.inputs[index] = taken;
            self.outputs[index] = output;
            self.missing[index] = marked;
        }
        self.unread = unread;
        result.is_finite().then_some(result)
    }
}
