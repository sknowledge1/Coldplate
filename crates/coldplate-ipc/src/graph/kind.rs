use serde::{Deserialize, Serialize};

use super::is_default;
use crate::i18n::{tr, tr_static, trc_static};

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
        #[serde(default, rename = "process")]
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

pub(super) const TIME: Port = Port {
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
            Self::Ramp => tr_static("Signal generator linear"),
            Self::Triangle => tr_static("Signal generator triangle"),
            Self::Square => tr_static("Signal generator rectangle"),
            Self::Sawtooth => tr_static("Signal generator sawtooth"),
            Self::Sine => tr_static("Signal generator sine"),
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
            Self::Round { .. } => tr_static("Round number"),
            // i18n: a kind of block: it looks a number up in a table of points
            Self::Table { .. } => tr_static("Table"),
            Self::Logarithm => tr_static("Logarithm"),
            // i18n: a kind of block: A to the power of B
            Self::Power => tr_static("Exponential function"),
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
            Self::And => tr_static("Logic And"),
            // i18n: a kind of block: the logical or
            Self::Or => tr_static("Logic Or"),
            // i18n: a kind of block: the logical not
            Self::Not => tr_static("Logic Not"),
            // i18n: a kind of block: it passes on one of two inputs
            Self::Switch => tr_static("Switch"),
            // i18n: a kind of block: it keeps the number it took last
            Self::Memory => tr_static("Memory"),
            // i18n: a kind of block: it gives 1 for a second when its input rises
            Self::Trigger => tr_static("Trigger"),
            Self::Storage => tr_static("Persistent storage"),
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
