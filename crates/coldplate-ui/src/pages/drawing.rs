use coldplate_ipc::i18n::tr;
use serde::{Deserialize, Serialize};

use super::palette::Colour;

const LINE: f32 = 1.33;
const CHARACTER: f32 = 0.52;
pub const DEPTH: usize = 32;
const FAR: f32 = 100_000.0;

pub(super) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn one() -> f32 {
    1.0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes a reference"
)]
fn is_one(value: &f32) -> bool {
    (*value - 1.0).abs() < f32::EPSILON
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Align {
    #[default]
    Stretch,
    Start,
    Centre,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Track {
    Auto,
    Share(f32),
    Pixels(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Compare {
    Equal,
    NotEqual,
    Smaller,
    SmallerOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    pub test: Compare,
    pub than: f64,
}

impl Condition {
    pub fn holds(self, value: f64) -> bool {
        match self.test {
            Compare::Equal => (value - self.than).abs() < 1e-9,
            Compare::NotEqual => (value - self.than).abs() >= 1e-9,
            Compare::Smaller => value < self.than,
            Compare::SmallerOrEqual => value <= self.than,
            Compare::Greater => value > self.than,
            Compare::GreaterOrEqual => value >= self.than,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Paint {
    Solid(Colour),
    Gradient {
        from: (f32, f32),
        to: (f32, f32),
        stops: Vec<(f32, Colour)>,
    },
    ByValue {
        otherwise: Colour,
        rules: Vec<(Condition, Colour)>,
    },
}

impl Paint {
    fn settle(&mut self) {
        let within = super::model::within;
        match self {
            Self::Solid(_) => {}
            Self::Gradient { from, to, stops } => {
                *from = (
                    within(from.0, -FAR, FAR, 0.0),
                    within(from.1, -FAR, FAR, 0.0),
                );
                *to = (within(to.0, -FAR, FAR, 1.0), within(to.1, -FAR, FAR, 1.0));
                for (position, _) in stops {
                    *position = within(*position, 0.0, 1.0, 0.0);
                }
            }
            Self::ByValue { rules, .. } => {
                rules.retain(|(condition, _)| condition.than.is_finite());
            }
        }
    }

    fn settled(&self, value: Option<f64>, opacity: f32) -> Brush {
        match self {
            Self::Solid(colour) => Brush::Solid(colour.faded(opacity)),
            Self::Gradient { from, to, stops } => Brush::Gradient {
                from: *from,
                to: *to,
                stops: stops
                    .iter()
                    .map(|&(position, colour)| (position, colour.faded(opacity)))
                    .collect(),
            },
            Self::ByValue { otherwise, rules } => {
                let chosen = value
                    .and_then(|value| {
                        rules
                            .iter()
                            .rev()
                            .find(|(condition, _)| condition.holds(value))
                    })
                    .map_or(*otherwise, |&(_, colour)| colour);
                Brush::Solid(chosen.faded(opacity))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    Words(Vec<String>),
    Name,
    Number {
        decimals: Option<u8>,
    },
    Unit,
    #[serde(skip)]
    Time {
        utc: bool,
        format: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "StoredText", into = "StoredText")]
pub struct Text {
    pub parts: Vec<Part>,
    pub size: f32,
    pub colour: Option<Paint>,
    pub bold: bool,
    pub turns: u8,
    pub wrap: bool,
    pub align: Align,
}

#[derive(Serialize, Deserialize)]
struct Clock {
    part: usize,
    utc: bool,
    format: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct StoredText {
    parts: Vec<Part>,
    size: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    colour: Option<Paint>,
    #[serde(skip_serializing_if = "is_default")]
    bold: bool,
    #[serde(skip_serializing_if = "is_default")]
    turns: u8,
    #[serde(skip_serializing_if = "is_default")]
    wrap: bool,
    #[serde(skip_serializing_if = "is_default")]
    align: Align,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    times: Vec<Clock>,
}

impl Default for StoredText {
    fn default() -> Self {
        Text::default().into()
    }
}

impl From<Text> for StoredText {
    fn from(text: Text) -> Self {
        let mut parts = text.parts;
        let mut times = Vec::new();
        for (part, stored) in parts.iter_mut().enumerate() {
            if let Part::Time { utc, format } = stored {
                times.push(Clock {
                    part,
                    utc: *utc,
                    format: std::mem::take(format),
                });
                *stored = Part::Words(Vec::new());
            }
        }
        Self {
            parts,
            size: text.size,
            colour: text.colour,
            bold: text.bold,
            turns: text.turns,
            wrap: text.wrap,
            align: text.align,
            times,
        }
    }
}

impl From<StoredText> for Text {
    fn from(stored: StoredText) -> Self {
        let mut parts = stored.parts;
        for clock in stored.times {
            if let Some(part) = parts.get_mut(clock.part) {
                *part = Part::Time {
                    utc: clock.utc,
                    format: clock.format,
                };
            }
        }
        Self {
            parts,
            size: stored.size,
            colour: stored.colour,
            bold: stored.bold,
            turns: stored.turns,
            wrap: stored.wrap,
            align: stored.align,
        }
    }
}

impl Default for Text {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            size: 12.0,
            colour: None,
            bold: false,
            turns: 0,
            wrap: false,
            align: Align::Stretch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Tiles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Layer,
    Grid {
        rows: Vec<Track>,
        columns: Vec<Track>,
    },
    Stack {
        sideways: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wrap: Option<Tiles>,
    },
    Rectangle,
    Ellipse,
    Polygon {
        points: Vec<(f32, f32)>,
    },
    Text(Text),
    Icon {
        name: String,
    },
    Image {
        path: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Motion {
    #[default]
    Still,
    Blink,
    Spin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Node {
    #[serde(skip_serializing_if = "is_default")]
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "is_default")]
    pub margin: [f32; 4],
    #[serde(skip_serializing_if = "is_default")]
    pub across: Align,
    #[serde(skip_serializing_if = "is_default")]
    pub down: Align,
    #[serde(skip_serializing_if = "is_default")]
    pub row: u16,
    #[serde(skip_serializing_if = "is_default")]
    pub column: u16,
    #[serde(skip_serializing_if = "is_default")]
    pub more_rows: u16,
    #[serde(skip_serializing_if = "is_default")]
    pub more_columns: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Paint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Paint>,
    #[serde(skip_serializing_if = "is_default")]
    pub stroke_width: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub radius: f32,
    #[serde(skip_serializing_if = "is_one")]
    pub opacity: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show: Option<Condition>,
    #[serde(skip_serializing_if = "is_default")]
    pub motion: Motion,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

impl Node {
    pub fn settle_to(&mut self, depth: usize) -> bool {
        self.settle_at(1, depth)
    }

    fn settle_at(&mut self, level: usize, depth: usize) -> bool {
        let within = super::model::within;
        self.width = self.width.map(|width| within(width, 0.0, FAR, 0.0));
        self.height = self.height.map(|height| within(height, 0.0, FAR, 0.0));
        for margin in &mut self.margin {
            *margin = within(*margin, -FAR, FAR, 0.0);
        }
        self.stroke_width = within(self.stroke_width, 0.0, 1000.0, 0.0);
        self.radius = within(self.radius, 0.0, FAR, 0.0);
        self.opacity = within(self.opacity, 0.0, 1.0, 1.0);
        self.show = self.show.filter(|condition| condition.than.is_finite());
        for paint in [&mut self.fill, &mut self.stroke].into_iter().flatten() {
            paint.settle();
        }
        match &mut self.kind {
            Kind::Text(text) => {
                text.size = within(text.size, 1.0, 1000.0, 12.0);
                if let Some(colour) = &mut text.colour {
                    colour.settle();
                }
            }
            Kind::Stack {
                wrap: Some(tiles), ..
            } => {
                for size in [&mut tiles.width, &mut tiles.height].into_iter().flatten() {
                    *size = within(*size, 0.0, FAR, 0.0);
                }
            }
            Kind::Grid { rows, columns } => {
                for track in rows.iter_mut().chain(columns.iter_mut()) {
                    *track = match *track {
                        Track::Auto => Track::Auto,
                        Track::Share(share) => Track::Share(within(share, 0.0, FAR, 1.0)),
                        Track::Pixels(pixels) if pixels.is_finite() => {
                            Track::Pixels(pixels.clamp(0.0, FAR))
                        }
                        Track::Pixels(_) => Track::Share(1.0),
                    };
                }
            }
            Kind::Polygon { points } => {
                for (x, y) in points {
                    *x = within(*x, -1000.0, 1000.0, 0.0);
                    *y = within(*y, -1000.0, 1000.0, 0.0);
                }
            }
            _ => {}
        }
        let mut cut = level >= depth && !self.children.is_empty();
        if cut {
            self.children.clear();
        }
        for child in &mut self.children {
            cut |= child.settle_at(level + 1, depth);
        }
        cut
    }
}

impl Default for Node {
    fn default() -> Self {
        Self {
            kind: Kind::Layer,
            width: None,
            height: None,
            margin: [0.0; 4],
            across: Align::Stretch,
            down: Align::Stretch,
            row: 0,
            column: 0,
            more_rows: 0,
            more_columns: 0,
            fill: None,
            stroke: None,
            stroke_width: 0.0,
            radius: 0.0,
            opacity: one(),
            show: None,
            motion: Motion::Still,
            children: Vec::new(),
        }
    }
}

impl Node {
    pub fn panel(colour: Colour) -> Self {
        Self {
            fill: Some(Paint::Solid(colour)),
            ..Self::default()
        }
    }

    pub fn words(words: &str, size: f32) -> Self {
        Self::text(vec![Part::Words(vec![words.to_string()])], size)
    }

    pub fn text(parts: Vec<Part>, size: f32) -> Self {
        Self {
            kind: Kind::Text(Text {
                parts,
                size,
                ..Text::default()
            }),
            ..Self::default()
        }
    }

    pub fn icon(name: &str, colour: Colour) -> Self {
        Self {
            kind: Kind::Icon {
                name: name.to_string(),
            },
            fill: Some(Paint::Solid(colour)),
            ..Self::default()
        }
    }

    pub fn at(mut self, across: Align, down: Align) -> Self {
        self.across = across;
        self.down = down;
        self
    }

    pub fn with_margin(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.margin = [left, top, right, bottom];
        self
    }

    pub fn with_children(mut self, children: Vec<Node>) -> Self {
        self.children = children;
        self
    }

    pub fn uses_value(&self) -> bool {
        let own = self.show.is_some()
            || [&self.fill, &self.stroke]
                .into_iter()
                .flatten()
                .any(|paint| matches!(paint, Paint::ByValue { .. }))
            || matches!(&self.kind, Kind::Text(text) if text.parts.iter().any(|part| !matches!(part, Part::Words(_) | Part::Time { .. }))
                || matches!(text.colour, Some(Paint::ByValue { .. })));
        own || self.children.iter().any(Self::uses_value)
    }

    pub fn times(&self) -> Vec<&Part> {
        let mut found = Vec::new();
        self.collect_times(&mut found);
        found
    }

    fn collect_times<'a>(&'a self, found: &mut Vec<&'a Part>) {
        if let Kind::Text(text) = &self.kind {
            let times = text.parts.iter();
            found.extend(times.filter(|part| matches!(part, Part::Time { .. })));
        }
        for child in &self.children {
            child.collect_times(found);
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Bound<'a> {
    pub name: &'a str,
    pub value: Option<f64>,
    pub unit: &'a str,
    pub decimals: usize,
    pub language: usize,
    pub times: &'a [(&'a Part, String)],
    pub roomy: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Brush {
    Solid(Colour),
    Gradient {
        from: (f32, f32),
        to: (f32, f32),
        stops: Vec<(f32, Colour)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Face {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Rectangle,
    Ellipse,
    Polygon(Vec<(f32, f32)>),
    Outline(String),
    Text {
        text: String,
        size: f32,
        bold: bool,
        wrap: bool,
        across: Align,
        down: Align,
        turns: u8,
        face: Face,
    },
    Icon(String),
    Image(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prim {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub shape: Shape,
    pub fill: Option<Brush>,
    pub stroke: Option<Brush>,
    pub stroke_width: f32,
    pub radius: f32,
    pub motion: Motion,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

pub fn text_of(text: &Text, bound: &Bound) -> String {
    let mut out = String::new();
    for part in &text.parts {
        match part {
            Part::Words(spellings) => {
                let chosen = spellings.get(bound.language).or_else(|| spellings.first());
                out.push_str(chosen.map_or("", String::as_str));
            }
            Part::Name => out.push_str(bound.name),
            Part::Number { decimals } => match bound.value {
                Some(value) => {
                    let decimals = decimals.map_or(bound.decimals, usize::from);
                    out.push_str(&format!("{value:.decimals$}"));
                }
                None => out.push_str("- - -"),
            },
            Part::Unit => out.push_str(bound.unit),
            Part::Time { .. } => {
                let now = bound.times.iter().find(|(time, _)| *time == part);
                out.push_str(now.map_or("", |(_, words)| words.as_str()));
            }
        }
    }
    out
}

struct Wrapped {
    slots: Vec<Area>,
    size: (f32, f32),
}

fn roomy_width(line: &str) -> f32 {
    let widths = line.chars().map(|letter| match letter {
        'i' | 'j' | 'l' | 'I' | '|' | '.' | ',' | ':' | ';' | '!' | '\'' | ' ' => 0.31,
        'f' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' | '/' | '"' => 0.42,
        'm' | 'M' | 'W' | '%' | '@' => 0.96,
        'w' | 'O' | 'Q' | 'N' | 'G' | 'D' | 'H' | 'U' => 0.8,
        'A'..='Z' | '+' | '=' | '<' | '>' | '~' | '&' | '#' => 0.68,
        '\0'..='\u{10ff}' => 0.62,
        _ => 1.02,
    });
    widths.sum()
}

fn wrapped(node: &Node, bound: &Bound, room: (f32, f32)) -> Wrapped {
    let Kind::Stack {
        sideways,
        wrap: Some(tiles),
    } = node.kind
    else {
        return Wrapped {
            slots: Vec::new(),
            size: (0.0, 0.0),
        };
    };
    let bound = &Bound {
        roomy: true,
        ..*bound
    };
    let turned = |(w, h): (f32, f32)| if sideways { (w, h) } else { (h, w) };
    let most = turned(room).0;
    let wishes: Vec<(f32, f32)> = node
        .children
        .iter()
        .map(|child| {
            let (w, h) = outer_wish(
                child,
                bound,
                (
                    tiles.width.unwrap_or(room.0),
                    tiles.height.unwrap_or(room.1),
                ),
            );
            turned((tiles.width.unwrap_or(w), tiles.height.unwrap_or(h)))
        })
        .collect();
    let mut lines: Vec<(usize, f32, f32)> = Vec::new();
    for &(length, depth) in &wishes {
        match lines.last_mut() {
            Some(line) if line.1 + length <= most + 0.01 => {
                *line = (line.0 + 1, line.1 + length, line.2.max(depth));
            }
            _ => lines.push((1, length, depth)),
        }
    }
    let mut slots = Vec::with_capacity(wishes.len());
    let mut left = wishes.iter();
    let mut down = 0.0;
    for &(count, _, depth) in &lines {
        let mut along = 0.0;
        for &(length, _) in left.by_ref().take(count) {
            let (x, y) = turned((along, down));
            let (w, h) = turned((length, depth));
            slots.push(Area { x, y, w, h });
            along += length;
        }
        down += depth;
    }
    let longest = lines.iter().map(|line| line.1).fold(0.0, f32::max);
    Wrapped {
        slots,
        size: turned((longest, down)),
    }
}

fn wish(node: &Node, bound: &Bound, room: (f32, f32)) -> (f32, f32) {
    let room = (node.width.unwrap_or(room.0), node.height.unwrap_or(room.1));
    let (mut w, mut h) = match &node.kind {
        Kind::Text(text) => {
            let words = text_of(text, bound);
            let longest = if bound.roomy {
                let weight = if text.bold { 1.08 } else { 1.0 };
                let lines = words.lines().map(|line| roomy_width(line) * weight);
                lines.fold(0.0, f32::max)
            } else {
                let longest = words.lines().map(|line| line.chars().count()).max();
                longest.unwrap_or(0) as f32 * CHARACTER
            };
            let lines = words.lines().count().max(1) as f32;
            let size = (longest * text.size, lines * text.size * LINE);
            if text.turns % 2 == 1 {
                (size.1, size.0)
            } else {
                size
            }
        }
        Kind::Rectangle
        | Kind::Ellipse
        | Kind::Polygon { .. }
        | Kind::Icon { .. }
        | Kind::Image { .. } => (0.0, 0.0),
        Kind::Layer => node
            .children
            .iter()
            .map(|child| outer_wish(child, bound, room))
            .fold((0.0_f32, 0.0_f32), |a, b| (a.0.max(b.0), a.1.max(b.1))),
        Kind::Stack { wrap: Some(_), .. } => wrapped(node, bound, room).size,
        Kind::Stack { sideways, .. } => node
            .children
            .iter()
            .map(|child| {
                outer_wish(
                    child,
                    bound,
                    if *sideways {
                        (f32::INFINITY, room.1)
                    } else {
                        (room.0, f32::INFINITY)
                    },
                )
            })
            .fold((0.0_f32, 0.0_f32), |a, b| {
                if *sideways {
                    (a.0 + b.0, a.1.max(b.1))
                } else {
                    (a.0.max(b.0), a.1 + b.1)
                }
            }),
        Kind::Grid { rows, columns } => {
            let wishes: Vec<(f32, f32)> = node
                .children
                .iter()
                .map(|child| outer_wish(child, bound, grid_room(rows, columns, child, room)))
                .collect();
            let along = |tracks: &[Track], pick: fn(&Node) -> u16, size: fn(&(f32, f32)) -> f32| {
                let tracks = if tracks.is_empty() {
                    &[Track::Share(1.0)][..]
                } else {
                    tracks
                };
                tracks
                    .iter()
                    .enumerate()
                    .map(|(index, track)| match track {
                        Track::Pixels(pixels) => *pixels,
                        Track::Auto | Track::Share(_) => node
                            .children
                            .iter()
                            .zip(&wishes)
                            .filter(|(child, _)| usize::from(pick(child)) == index)
                            .map(|(_, wish)| size(wish))
                            .fold(0.0, f32::max),
                    })
                    .sum::<f32>()
            };
            (
                along(columns, |child| child.column, |wish| wish.0),
                along(rows, |child| child.row, |wish| wish.1),
            )
        }
    };
    if let Some(width) = node.width {
        w = width;
    }
    if let Some(height) = node.height {
        h = height;
    }
    (w, h)
}

fn grid_room(rows: &[Track], columns: &[Track], child: &Node, room: (f32, f32)) -> (f32, f32) {
    let along = |tracks: &[Track], first: u16, room: f32| match tracks {
        [] | [Track::Share(_)] => room,
        _ => match tracks.get(usize::from(first)) {
            Some(Track::Pixels(pixels)) => *pixels,
            _ => f32::INFINITY,
        },
    };
    (
        along(columns, child.column, room.0),
        along(rows, child.row, room.1),
    )
}

fn outer_wish(node: &Node, bound: &Bound, room: (f32, f32)) -> (f32, f32) {
    let margin = (
        node.margin[0] + node.margin[2],
        node.margin[1] + node.margin[3],
    );
    let room = ((room.0 - margin.0).max(0.0), (room.1 - margin.1).max(0.0));
    let (w, h) = wish(node, bound, room);
    (
        w + node.margin[0] + node.margin[2],
        h + node.margin[1] + node.margin[3],
    )
}

fn tracks(defined: &[Track], total: f32, wished: impl Fn(usize) -> f32) -> Vec<(f32, f32)> {
    let defined = if defined.is_empty() {
        &[Track::Share(1.0)][..]
    } else {
        defined
    };
    let mut sizes: Vec<f32> = defined
        .iter()
        .enumerate()
        .map(|(index, track)| match track {
            Track::Pixels(pixels) => *pixels,
            Track::Auto => wished(index),
            Track::Share(_) => 0.0,
        })
        .collect();
    let taken: f32 = sizes.iter().sum();
    let shares: f32 = defined
        .iter()
        .map(|track| match track {
            Track::Share(share) => share.max(0.0),
            _ => 0.0,
        })
        .sum();
    if shares > 0.0 {
        let left = (total - taken).max(0.0);
        for (size, track) in sizes.iter_mut().zip(defined) {
            if let Track::Share(share) = track {
                *size = left * share.max(0.0) / shares;
            }
        }
    }
    let mut start = 0.0;
    sizes
        .into_iter()
        .map(|size| {
            let track = (start, size);
            start += size;
            track
        })
        .collect()
}

fn settle(align: Align, fixed: Option<f32>, wished: f32, start: f32, room: f32) -> (f32, f32) {
    let size = match (fixed, align) {
        (Some(size), _) => size,
        (None, Align::Stretch) => room,
        (None, _) => wished.min(room.max(0.0)),
    };
    let offset = match align {
        Align::Stretch | Align::Centre => (room - size) / 2.0,
        Align::Start => 0.0,
        Align::End => room - size,
    };
    (start + offset, size)
}

fn place(node: &Node, room: Area, bound: &Bound, opacity: f32, out: &mut Vec<Prim>) {
    if let Some(condition) = node.show
        && !bound.value.is_some_and(|value| condition.holds(value))
    {
        return;
    }
    let opacity = opacity * node.opacity;
    let room = Area {
        x: room.x + node.margin[0],
        y: room.y + node.margin[1],
        w: (room.w - node.margin[0] - node.margin[2]).max(0.0),
        h: (room.h - node.margin[1] - node.margin[3]).max(0.0),
    };
    let brush = |paint: &Option<Paint>| paint.as_ref().map(|p| p.settled(bound.value, opacity));

    if let Kind::Text(text) = &node.kind {
        place_text(node, text, room, bound, opacity, out);
        return;
    }

    let wished = wish(node, bound, (room.w, room.h));
    let (x, w) = settle(node.across, node.width, wished.0, room.x, room.w);
    let (y, h) = settle(node.down, node.height, wished.1, room.y, room.h);
    let area = Area { x, y, w, h };
    let mut paint = |shape: Shape, fill: Option<Brush>| {
        let stroke = brush(&node.stroke).filter(|_| node.stroke_width > 0.0);
        if fill.is_none() && stroke.is_none() {
            return;
        }
        out.push(Prim {
            x,
            y,
            w,
            h,
            shape,
            fill,
            stroke_width: if stroke.is_some() {
                node.stroke_width
            } else {
                0.0
            },
            stroke,
            radius: node.radius,
            motion: node.motion,
        });
    };

    match &node.kind {
        Kind::Text(_) => unreachable!("texts are placed above"),
        Kind::Rectangle => paint(Shape::Rectangle, brush(&node.fill)),
        Kind::Ellipse => paint(Shape::Ellipse, brush(&node.fill)),
        Kind::Polygon { points } => paint(Shape::Polygon(points.clone()), brush(&node.fill)),
        Kind::Icon { name } => {
            let fill = brush(&node.fill).unwrap_or(Brush::Solid(Colour::WHITE.faded(opacity)));
            paint(Shape::Icon(name.clone()), Some(fill));
        }
        Kind::Image { path } => {
            let fill = Brush::Solid(Colour::WHITE.faded(opacity));
            paint(Shape::Image(path.clone()), Some(fill));
        }
        Kind::Layer => {
            paint(Shape::Rectangle, brush(&node.fill));
            for child in &node.children {
                place(child, area, bound, opacity, out);
            }
        }
        Kind::Stack { wrap: Some(_), .. } => {
            paint(Shape::Rectangle, brush(&node.fill));
            let slots = wrapped(node, bound, (w, h)).slots;
            let bound = &Bound {
                roomy: true,
                ..*bound
            };
            for (child, slot) in node.children.iter().zip(slots) {
                let slot = Area {
                    x: x + slot.x,
                    y: y + slot.y,
                    ..slot
                };
                place(child, slot, bound, opacity, out);
            }
        }
        Kind::Stack { sideways, .. } => {
            paint(Shape::Rectangle, brush(&node.fill));
            let mut at = 0.0;
            for child in &node.children {
                let wished = outer_wish(
                    child,
                    bound,
                    if *sideways {
                        (f32::INFINITY, h)
                    } else {
                        (w, f32::INFINITY)
                    },
                );
                let slot = if *sideways {
                    Area {
                        x: x + at,
                        y,
                        w: wished.0,
                        h,
                    }
                } else {
                    Area {
                        x,
                        y: y + at,
                        w,
                        h: wished.1,
                    }
                };
                at += if *sideways { wished.0 } else { wished.1 };
                place(child, slot, bound, opacity, out);
            }
        }
        Kind::Grid { rows, columns } => {
            paint(Shape::Rectangle, brush(&node.fill));
            let wishes: Vec<(f32, f32)> = node
                .children
                .iter()
                .map(|child| outer_wish(child, bound, grid_room(rows, columns, child, (w, h))))
                .collect();
            let wished_in = |pick: fn(&Node) -> u16, size: fn(&(f32, f32)) -> f32, index: usize| {
                node.children
                    .iter()
                    .zip(&wishes)
                    .filter(|(child, _)| usize::from(pick(child)) == index)
                    .map(|(_, wish)| size(wish))
                    .fold(0.0, f32::max)
            };
            let across = tracks(columns, w, |index| {
                wished_in(|child| child.column, |wish| wish.0, index)
            });
            let down = tracks(rows, h, |index| {
                wished_in(|child| child.row, |wish| wish.1, index)
            });
            let span = |tracks: &[(f32, f32)], first: u16, more: u16| {
                let first = usize::from(first).min(tracks.len() - 1);
                let last = (first + usize::from(more)).min(tracks.len() - 1);
                let start = tracks[first].0;
                (start, tracks[last].0 + tracks[last].1 - start)
            };
            for child in &node.children {
                let (cell_x, cell_w) = span(&across, child.column, child.more_columns);
                let (cell_y, cell_h) = span(&down, child.row, child.more_rows);
                let cell = Area {
                    x: x + cell_x,
                    y: y + cell_y,
                    w: cell_w,
                    h: cell_h,
                };
                place(child, cell, bound, opacity, out);
            }
        }
    }
}

pub fn leave_out_pictures(node: &mut Node, known: &[String]) -> bool {
    let mut left_out = false;
    if let Kind::Image { path } = &mut node.kind
        && !known.contains(path)
    {
        path.clear();
        left_out = true;
    }
    for child in &mut node.children {
        left_out |= leave_out_pictures(child, known);
    }
    left_out
}

pub fn unshown_picture(prim: &Prim) -> Vec<Prim> {
    const SIZE: f32 = 11.0;
    const ROOM: (f32, f32) = (110.0, 70.0);
    const WORDS: f32 = 34.0;
    if prim.w < ROOM.0 || prim.h < ROOM.1 {
        return vec![prim.clone()];
    }
    let picture = Prim {
        h: prim.h - WORDS,
        ..prim.clone()
    };
    let words = Prim {
        y: prim.y + prim.h - WORDS,
        h: WORDS,
        shape: Shape::Text {
            // i18n: stands in the place of a picture that XAML code asks for
            text: tr("Pictures in code are not shown"),
            size: SIZE,
            bold: false,
            wrap: true,
            across: Align::Centre,
            down: Align::Start,
            turns: 0,
            face: Face::default(),
        },
        motion: Motion::Still,
        ..prim.clone()
    };
    vec![picture, words]
}

fn place_text(
    node: &Node,
    text: &Text,
    room: Area,
    bound: &Bound,
    opacity: f32,
    out: &mut Vec<Prim>,
) {
    let words = text_of(text, bound);
    if words.is_empty() {
        return;
    }
    let colour = text
        .colour
        .as_ref()
        .map_or(Brush::Solid(Colour::WHITE.faded(opacity)), |paint| {
            paint.settled(bound.value, opacity)
        });
    let line = text.size * LINE;
    let inside = |align: Align, own: Align| match align {
        Align::Stretch if own == Align::Stretch => Align::Start,
        Align::Stretch => own,
        other => other,
    };
    let (area, across, down) = match text.turns % 4 {
        turns @ (1 | 3) => {
            let (x, w) = settle(node.across, node.width, line, room.x, room.w);
            let along = match (node.down, turns) {
                (Align::Centre, _) => Align::Centre,
                (Align::End, 3) | (Align::Start | Align::Stretch, 1) => Align::Start,
                _ => Align::End,
            };
            (
                Area {
                    x,
                    y: room.y,
                    w,
                    h: room.h,
                },
                along,
                Align::Centre,
            )
        }
        _ => {
            let (x, w) = match node.width {
                Some(width) => settle(node.across, Some(width), width, room.x, room.w),
                None => (room.x, room.w),
            };
            (
                Area {
                    x,
                    y: room.y,
                    w,
                    h: room.h,
                },
                inside(node.across, text.align),
                inside(node.down, Align::Start),
            )
        }
    };
    out.push(Prim {
        x: area.x,
        y: area.y,
        w: area.w,
        h: area.h,
        shape: Shape::Text {
            text: words,
            size: text.size,
            bold: text.bold,
            wrap: text.wrap,
            across,
            down,
            turns: text.turns % 4,
            face: Face::default(),
        },
        fill: Some(colour),
        stroke: None,
        stroke_width: 0.0,
        radius: 0.0,
        motion: node.motion,
    });
}

pub fn lay_out(node: &Node, width: f32, height: f32, bound: &Bound) -> Vec<Prim> {
    let mut out = Vec::new();
    let room = Area {
        x: 0.0,
        y: 0.0,
        w: width,
        h: height,
    };
    place(node, room, bound, 1.0, &mut out);
    out
}
