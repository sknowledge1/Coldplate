use serde::{Deserialize, Serialize};

use super::palette::Colour;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub at: f64,
    pub colour: Colour,
}

impl Stop {
    pub const fn new(at: f64, colour: u32) -> Self {
        Self {
            at,
            colour: Colour::rgb(colour),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Blend {
    #[default]
    Gradient,
    Steps,
    Single,
}

impl Blend {
    pub const ALL: [Self; 3] = [Self::Gradient, Self::Steps, Self::Single];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cap {
    #[default]
    Round,
    Flat,
    Triangle,
}

impl Cap {
    pub const ALL: [Self; 3] = [Self::Round, Self::Flat, Self::Triangle];
}

pub const FOREGROUND: [Stop; 4] = [
    Stop::new(0.0, 0x00_77AD),
    Stop::new(40.0, 0x00_6D3D),
    Stop::new(75.0, 0xBC_6700),
    Stop::new(80.0, 0x8E_2530),
];

pub const BACKGROUND: [Stop; 2] = [Stop::new(0.0, 0x3F_3F3F), Stop::new(100.0, 0x56_5656)];

fn sorted(stops: &[Stop]) -> Vec<Stop> {
    let mut stops = stops.to_vec();
    stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    stops
}

fn mixed(from: Colour, to: Colour, t: f64) -> Colour {
    let t = t.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let (a, b) = (
            f64::from((from.0 >> shift) as u8),
            f64::from((to.0 >> shift) as u8),
        );
        ((a + (b - a) * t).round() as u32) << shift
    };
    Colour(channel(24) | channel(16) | channel(8) | channel(0))
}

pub fn colour_at(stops: &[Stop], value: f64, blend: Blend) -> Colour {
    let stops = sorted(stops);
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return Colour::TRANSPARENT;
    };
    if value.is_nan() || value <= first.at {
        return first.colour;
    }
    if value >= last.at {
        return last.colour;
    }
    let next = stops.iter().position(|stop| stop.at > value).unwrap_or(0);
    let (before, after) = (stops[next - 1], stops[next]);
    match blend {
        Blend::Steps => before.colour,
        Blend::Gradient | Blend::Single => {
            let span = after.at - before.at;
            let t = if span > 0.0 {
                (value - before.at) / span
            } else {
                1.0
            };
            mixed(before.colour, after.colour, t)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    pub from: f32,
    pub to: f32,
    pub from_colour: Colour,
    pub to_colour: Colour,
}

pub fn stretches(
    stops: &[Stop],
    blend: Blend,
    (low, high): (f64, f64),
    sweep: f32,
    value: f64,
) -> Vec<Stretch> {
    if stops.is_empty() {
        return Vec::new();
    }
    if blend == Blend::Single {
        let colour = colour_at(stops, value, blend);
        return vec![Stretch {
            from: 0.0,
            to: sweep,
            from_colour: colour,
            to_colour: colour,
        }];
    }
    let span = (high - low).max(f64::MIN_POSITIVE);
    let angle = |value: f64| (((value - low) / span) as f32).clamp(0.0, 1.0) * sweep;
    let mut marks = vec![low];
    marks.extend(
        sorted(stops)
            .iter()
            .map(|stop| stop.at)
            .filter(|at| *at > low && *at < high),
    );
    marks.push(high);
    marks.dedup();
    marks
        .windows(2)
        .map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let (from_colour, to_colour) = match blend {
                Blend::Steps => {
                    let colour = colour_at(stops, from, blend);
                    (colour, colour)
                }
                _ => (colour_at(stops, from, blend), colour_at(stops, to, blend)),
            };
            Stretch {
                from: angle(from),
                to: angle(to),
                from_colour,
                to_colour,
            }
        })
        .collect()
}
