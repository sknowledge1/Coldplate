use crate::i18n::tr_later;
use coldplate_proto::octo::{Effect, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE};

#[derive(Clone, Copy)]
pub enum Control {
    Slider(usize, &'static str, i32, i32),
    Switch(i32, &'static str),
    Colour(usize, &'static str),
    Colours,
    Limits,
}

use Control::{Colour as Fixed, Colours, Limits, Slider, Switch};

pub const SPEED: &str = "Speed";
const SMOOTHNESS: &str = tr_later("Smoothness");
const WIDTH: &str = tr_later("Width");
const REVERSE: &str = tr_later("Reverse direction");
const RANDOM: &str = tr_later("Random colour");
const BACKGROUND: &str = tr_later("Background");
const COLOUR: &str = tr_later("Colour");
const COLOUR_1: &str = tr_later("Colour 1");
const COLOUR_2: &str = tr_later("Colour 2");
const COLOUR_RANGE: &str = tr_later("Colour range");
pub const ROTATION: &str = tr_later("Rotation");
pub const INTENSITY: &str = tr_later("Intensity");
const START_DELAY: &str = tr_later("Start delay");
const SHORTEST_INTERVAL: &str = tr_later("Shortest interval");
const LONGEST_INTERVAL: &str = tr_later("Longest interval");

/// What a data source controls through one switch and one curve of an LED record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driven {
    Speed,
    Rotation,
    Intensity,
    Brightness,
    Saturation,
}

impl Driven {
    /// Whether the curve stores its output as 0 to 100 instead of 0 to 255.
    pub fn in_percent(self) -> bool {
        matches!(self, Self::Speed | Self::Rotation | Self::Intensity)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceCurve {
    /// The record's `speed` fields.
    First,
    /// The record's `brightness` fields.
    Second,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BySource {
    pub flag: i32,
    pub curve: SourceCurve,
    pub driven: Driven,
}

impl BySource {
    const fn first(driven: Driven) -> Self {
        Self {
            flag: FLAG_SPEED_BY_SOURCE,
            curve: SourceCurve::First,
            driven,
        }
    }

    const fn second(driven: Driven) -> Self {
        Self {
            flag: FLAG_BRIGHTNESS_BY_SOURCE,
            curve: SourceCurve::Second,
            driven,
        }
    }
}

/// The switches the Windows software shows with a data source on OCTO and QUADRO.
pub fn by_source(effect: Effect) -> Vec<BySource> {
    use Driven::{Brightness, Intensity, Rotation, Saturation, Speed};
    let (first, second) = match effect {
        _ if effect.follows_sound() || effect.follows_screen() => return Vec::new(),
        Effect::SingleColour => (Brightness, Some(Saturation)),
        Effect::Breathing => (Speed, Some(Intensity)),
        Effect::Flame => (Intensity, None),
        Effect::ColourSwitch => (Brightness, None),
        Effect::BarGraph | Effect::ColourGradient => (Rotation, None),
        _ => (Speed, Some(Brightness)),
    };
    let mut switches = vec![BySource::first(first)];
    switches.extend(second.map(BySource::second));
    switches
}

/// The switches of the high flow NEXT, never compared with the Windows software.
pub fn by_source_on_highflow(effect: Effect) -> Vec<BySource> {
    use Driven::{Brightness, Rotation, Speed};
    let brightness = BySource::second(Brightness);
    match effect {
        _ if effect.follows_sound() || effect.follows_screen() => Vec::new(),
        Effect::SingleColour | Effect::Flame => vec![brightness],
        Effect::ColourSwitch => vec![BySource {
            flag: FLAG_SPEED_BY_SOURCE,
            ..brightness
        }],
        Effect::BarGraph | Effect::ColourGradient => vec![BySource::first(Rotation), brightness],
        _ => vec![BySource::first(Speed), brightness],
    }
}

pub fn random_replaces_colours(effect: Effect) -> bool {
    matches!(
        effect,
        Effect::ColourChange
            | Effect::Blinking
            | Effect::ColourSequence
            | Effect::Sequence
            | Effect::Scanner
            | Effect::Laser
            | Effect::Wave
    )
}

pub fn controls(effect: Effect) -> Vec<Control> {
    match effect {
        Effect::RotatingRainbow => vec![
            Fixed(0, COLOUR),
            Slider(0, SPEED, 0, 100),
            Slider(1, COLOUR_RANGE, 0, 100),
            Switch(0x02, REVERSE),
        ],
        Effect::SwipingRainbow => vec![
            Fixed(0, tr_later("Point colour")),
            Fixed(1, tr_later("Strip colour")),
            Slider(0, tr_later("Point speed"), 1, 100),
            Slider(1, tr_later("Point smoothness"), 1, 100),
            Slider(2, tr_later("Point size"), 1, 100),
            Slider(3, tr_later("Colour change speed"), 1, 100),
            Slider(4, COLOUR_RANGE, 1, 100),
            Switch(0x01, REVERSE),
        ],
        Effect::SingleColour => vec![Fixed(0, COLOUR)],
        Effect::Breathing => vec![
            Fixed(0, COLOUR),
            Slider(0, SPEED, 1, 100),
            Slider(1, INTENSITY, 1, 100),
            Slider(2, tr_later("Pause at full brightness"), 1, 100),
            Slider(3, tr_later("Pause at the least brightness"), 1, 100),
        ],
        Effect::ColourShift => vec![
            Fixed(0, COLOUR),
            Slider(0, SPEED, 0, 100),
            Slider(1, COLOUR_RANGE, 0, 100),
            Slider(2, tr_later("Total area"), 1, 100),
            Switch(0x02, REVERSE),
        ],
        Effect::ColourChange => vec![
            Colours,
            Slider(0, SPEED, 1, 100),
            Switch(0x04, tr_later("Fade")),
            Switch(0x08, RANDOM),
            Switch(0x10, tr_later("Slide the colours")),
        ],
        Effect::Blinking => vec![
            Fixed(0, BACKGROUND),
            Colours,
            Slider(0, SPEED, 1, 100),
            Switch(0x02, tr_later("Fade in")),
            Switch(0x04, tr_later("Fade out")),
            Switch(0x08, RANDOM),
            Switch(0x10, tr_later("Slide the colours")),
        ],
        Effect::ColourSequence => vec![
            Colours,
            Slider(0, SPEED, 1, 100),
            Slider(1, SMOOTHNESS, 0, 100),
            Slider(4, tr_later("Colour change speed"), 1, 100),
            Switch(0x02, REVERSE),
            Switch(0x08, RANDOM),
        ],
        Effect::Sequence => vec![
            Fixed(0, BACKGROUND),
            Colours,
            Slider(0, SPEED, 1, 100),
            Slider(1, SMOOTHNESS, 0, 100),
            Slider(3, tr_later("Pause after the sequence"), 1, 100),
            Slider(4, tr_later("Pause before the sequence"), 1, 100),
            Switch(0x04, tr_later("Fade")),
            Switch(0x08, RANDOM),
            Switch(0x02, REVERSE),
        ],
        Effect::Scanner | Effect::Laser => vec![
            Fixed(0, BACKGROUND),
            Fixed(1, COLOUR_1),
            Fixed(2, COLOUR_2),
            Slider(0, SPEED, 0, 100),
            Slider(1, SMOOTHNESS, 0, 100),
            Slider(2, WIDTH, 1, 100),
            Slider(3, START_DELAY, 0, 100),
            Slider(4, SHORTEST_INTERVAL, 0, 100),
            Slider(5, LONGEST_INTERVAL, 0, 100),
            Switch(0x40, tr_later("Change the colour")),
            Switch(0x08, RANDOM),
            Switch(0x02, REVERSE),
            Switch(0x20, tr_later("Second colour mode")),
            Switch(0x80, tr_later("Circular")),
        ],
        Effect::Wave => vec![
            Fixed(0, BACKGROUND),
            Colours,
            Slider(0, SPEED, 0, 100),
            Slider(1, SMOOTHNESS, 0, 100),
            Slider(2, WIDTH, 1, 100),
            Slider(5, START_DELAY, 0, 100),
            Slider(7, LONGEST_INTERVAL, 0, 100),
            Switch(0x02, REVERSE),
            Switch(0x08, RANDOM),
            Switch(0x80, tr_later("Circular")),
        ],
        Effect::Flame => vec![
            Fixed(0, BACKGROUND),
            Fixed(1, COLOUR_1),
            Fixed(2, COLOUR_2),
            Slider(0, INTENSITY, 1, 100),
        ],
        Effect::Rain | Effect::Snowfall | Effect::Stardust => vec![
            Fixed(0, BACKGROUND),
            Fixed(1, COLOUR),
            Slider(0, tr_later("Drop speed"), 1, 100),
            Slider(1, tr_later("Drops at a time"), 1, 4),
            Slider(2, tr_later("Drop size"), 1, 100),
            Slider(3, tr_later("Drop smoothness"), 1, 100),
            Slider(4, tr_later("Run time"), 0, 100),
            Slider(5, SHORTEST_INTERVAL, 0, 100),
            Slider(6, LONGEST_INTERVAL, 0, 100),
            Switch(0x02, REVERSE),
            Switch(0x08, RANDOM),
            Switch(0x10, tr_later("Snow")),
        ],
        Effect::ColourSwitch => vec![
            Limits,
            Switch(0x01, tr_later("Fade")),
            Switch(0x02, tr_later("Blink")),
        ],
        Effect::BarGraph => vec![
            Fixed(0, BACKGROUND),
            Fixed(1, tr_later("Peak value")),
            Limits,
            Slider(2, ROTATION, 0, 100),
            Switch(0x02, tr_later("Show the bar")),
            Switch(0x04, tr_later("Show the parts")),
            Switch(0x01, tr_later("Fade the parts")),
            Switch(0x20, tr_later("Show the peak value")),
            Switch(0x80, tr_later("Blink")),
        ],
        Effect::ColourGradient => vec![
            Fixed(0, COLOUR),
            Fixed(1, BACKGROUND),
            Limits,
            Slider(2, ROTATION, 0, 100),
            Switch(0x08, REVERSE),
            Switch(0x10, tr_later("Reverse the rotation")),
        ],
        Effect::SoundBars => vec![
            Fixed(0, BACKGROUND),
            Limits,
            Switch(0x02, tr_later("Show the bar")),
            Switch(0x04, tr_later("Show the parts")),
        ],
        Effect::Ambient => vec![Fixed(0, BACKGROUND)],
        Effect::SoundFlash | Effect::SoundSlider | Effect::SoundShift => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_curve_starts_at_the_full_output_of_its_scale() {
        for effect in Effect::ALL {
            let record = effect.defaults(0, 0, 15);
            for switch in by_source(effect) {
                let curve = match switch.curve {
                    SourceCurve::First => record.speed,
                    SourceCurve::Second => record.brightness,
                };
                let full = if switch.driven.in_percent() { 100 } else { 255 };
                assert_eq!(curve.at_to, full, "{effect:?} {:?}", switch.driven);
            }
        }
    }
}
