use std::fmt::Write as _;

use coldplate_ipc::i18n::trf;

use super::drawing::{Align, Brush, Face, Motion, Prim, Shape};
use super::model::{
    Band, ChartRange, DIAL_SWEEP, NameLook, NumberLook, StatisticsPlace, ValueLook,
};
use super::palette::Colour;

pub const TITLE_BAR: f32 = 20.0;
const TITLE_BAND: Colour = Colour::rgb(0x26_313D);
const TITLE_INK: Colour = Colour::rgb(0xE4_EAF0);
const TITLE_SIZE: f32 = 12.0;
const BAR_MARGIN: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Statistics {
    pub highest: f64,
    pub lowest: f64,
    pub average: f64,
    pub seconds: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub title: &'a str,
    pub number: &'a str,
    pub unit: &'a str,
    pub statistics: Option<Statistics>,
    pub decimals: usize,
}

impl Shown<'_> {
    pub fn text(&self) -> String {
        if self.unit.is_empty() {
            self.number.to_string()
        } else {
            format!("{} {}", self.number, self.unit)
        }
    }

    pub fn statistics_texts(&self) -> Vec<String> {
        let Some(statistics) = self.statistics else {
            return Vec::new();
        };
        let decimals = self.decimals;
        let written = |value: f64| format!("{value:.decimals$}");
        let covered = if statistics.seconds < 60 {
            // i18n: how long the statistics look back; s is short for seconds
            trf("{0} s", &[&statistics.seconds])
        } else {
            // i18n: how long the statistics look back; m is short for minutes
            trf("{0} m", &[&(statistics.seconds / 60)])
        };
        vec![
            // i18n: the highest value over the time looked back
            trf("max {0}", &[&written(statistics.highest)]),
            // i18n: the lowest value over the time looked back
            trf("min {0}", &[&written(statistics.lowest)]),
            // i18n: the average value over the time looked back; ø is the sign for it
            trf("ø {0}", &[&written(statistics.average)]),
            covered,
        ]
    }
}

fn rectangle(x: f32, y: f32, w: f32, h: f32, colour: Colour) -> Prim {
    Prim {
        x,
        y,
        w,
        h,
        shape: Shape::Rectangle,
        fill: Some(Brush::Solid(colour)),
        stroke: None,
        stroke_width: 0.0,
        radius: 0.0,
        motion: Motion::Still,
    }
}

pub const FAN_MARGINS: (f32, f32) = (150.0, 54.0);
const FAN_PLOT_TOP: f32 = 30.0;

pub fn fan_words(
    (w, h): (f32, f32),
    title: &str,
    value: &str,
    scale: f32,
    sides: [&str; 3],
    percent: &str,
    colour: Colour,
) -> Vec<Prim> {
    const INK: Colour = Colour::rgb(0xE9_EFF5);
    let speed_x = (w - 188.0).max(0.0);
    let mut prims = vec![
        words(
            title,
            (8.0, 4.0, (speed_x - 16.0).max(0.0), 20.0),
            14.0,
            INK,
            Align::Start,
            Align::Start,
        ),
        words(
            value,
            (speed_x, 4.0, 82.0, 20.0),
            14.0,
            INK,
            Align::End,
            Align::Start,
        ),
        words(
            percent,
            (w - 34.0, 5.0, 30.0, 14.0),
            9.0,
            colour,
            Align::Centre,
            Align::Start,
        ),
    ];
    for sixths in 1..6u8 {
        let part = f32::from(sixths) / 6.0;
        prims.push(words(
            &format!("{:.0}-", scale * part),
            (
                0.0,
                FAN_PLOT_TOP + (1.0 - part) * (h - FAN_MARGINS.1) - 6.0,
                44.0,
                12.0,
            ),
            9.0,
            INK,
            Align::End,
            Align::Start,
        ));
    }
    for (place, side) in sides.into_iter().enumerate() {
        let area = (
            w - 98.0,
            8.0 + place as f32 * (h - 12.0) / 3.0,
            60.0,
            (h - 28.0) / 3.0,
        );
        prims.push(rectangle(
            area.0,
            area.1,
            area.2,
            area.3,
            super::model::TILE,
        ));
        prims.push(words(side, area, 11.0, INK, Align::Centre, Align::Centre));
    }
    prims
}

fn words(
    text: &str,
    area: (f32, f32, f32, f32),
    size: f32,
    colour: Colour,
    across: Align,
    down: Align,
) -> Prim {
    Prim {
        x: area.0,
        y: area.1,
        w: area.2,
        h: area.3,
        shape: Shape::Text {
            text: text.to_string(),
            size,
            bold: false,
            wrap: false,
            across,
            down,
            turns: 0,
            face: Face::default(),
        },
        fill: Some(Brush::Solid(colour)),
        stroke: None,
        stroke_width: 0.0,
        radius: 0.0,
        motion: Motion::Still,
    }
}

fn outline(w: f32, h: f32, commands: String, colour: Colour, width: f32) -> Prim {
    Prim {
        x: 0.0,
        y: 0.0,
        w,
        h,
        shape: Shape::Outline(commands),
        fill: None,
        stroke: Some(Brush::Solid(colour)),
        stroke_width: width,
        radius: 0.0,
        motion: Motion::Still,
    }
}

fn face(look: &ValueLook) -> Face {
    Face {
        family: String::new(),
        weight: look.weight,
    }
}

type Area = (f32, f32, f32, f32);

pub fn likely_width(chars: usize, size: f32) -> f32 {
    chars as f32 * size * 0.55
}

fn fitting(chars: usize, size: f32, (width, height): (f32, f32)) -> f32 {
    size.min(height / 1.2)
        .min(width / likely_width(chars.max(1), 1.0))
        .max(1.0)
}

fn styled(
    look: &ValueLook,
    text: &str,
    area: Area,
    size: f32,
    colour: Colour,
    (across, down): (Align, Align),
) -> Prim {
    let mut prim = words(text, area, size, colour, across, down);
    if let Shape::Text { face: own, .. } = &mut prim.shape {
        *own = face(look);
    }
    prim
}

fn title_bar(
    look: &ValueLook,
    (w, h): (f32, f32),
    shown: &Shown,
    value: bool,
    out: &mut Vec<Prim>,
) -> f32 {
    if !look.show_title {
        return 0.0;
    }
    let band = TITLE_BAR.min(h);
    out.push(rectangle(0.0, 0.0, w, band, TITLE_BAND));
    let area = (6.0, 0.0, (w - 12.0).max(0.0), band);
    out.push(words(
        shown.title,
        area,
        TITLE_SIZE,
        TITLE_INK,
        Align::Start,
        Align::Centre,
    ));
    if value {
        out.push(words(
            &shown.text(),
            area,
            TITLE_SIZE,
            TITLE_INK,
            Align::End,
            Align::Centre,
        ));
    }
    band
}

fn statistics_block(look: &ValueLook, shown: &Shown, area: Area, out: &mut Vec<Prim>) -> Area {
    if !look.statistics {
        return area;
    }
    let (x, y, w, h) = area;
    let colour = look.statistics_colour.unwrap_or(look.colour);
    let texts = shown.statistics_texts();
    match look.statistics_place {
        StatisticsPlace::Right => {
            let longest = texts
                .iter()
                .map(|text| text.chars().count())
                .max()
                .unwrap_or(7)
                .max(7);
            let column = (likely_width(longest, look.statistics_size) + 10.0).min(w * 0.5);
            let cell = h / 4.0;
            let size = fitting(longest, look.statistics_size, (column - 4.0, cell));
            for (row, text) in texts.iter().enumerate() {
                out.push(styled(
                    look,
                    text,
                    (x + w - column, y + cell * row as f32, column - 4.0, cell),
                    size,
                    colour,
                    (Align::Start, Align::Centre),
                ));
            }
            (x, y, (w - column).max(0.0), h)
        }
        StatisticsPlace::Bottom => {
            const MARGIN: f32 = 6.0;
            let chars: Vec<usize> = if texts.is_empty() {
                vec![9; 4]
            } else {
                texts.iter().map(|text| text.chars().count()).collect()
            };
            let all: usize = chars.iter().sum();
            let gaps = (chars.len().saturating_sub(1)) as f32;
            let room = (w - 2.0 * MARGIN).max(1.0);
            let wanted =
                likely_width(all, look.statistics_size) + gaps * look.statistics_size * 0.6;
            let size = if wanted > room {
                look.statistics_size * room / wanted
            } else {
                look.statistics_size
            };
            let row = (size * 1.4 + 4.0).min(h * 0.5);
            let size = size.min(row / 1.2).max(1.0);
            let spare = (room - likely_width(all, size)).max(0.0) / gaps.max(1.0);
            let mut left = x + MARGIN;
            for (text, chars) in texts.iter().zip(&chars) {
                let width = likely_width(*chars, size);
                out.push(styled(
                    look,
                    text,
                    (left, y + h - row, width + spare.min(size), row),
                    size,
                    colour,
                    (Align::Start, Align::Centre),
                ));
                left += width + spare;
            }
            (x, y, w, (h - row).max(0.0))
        }
    }
}

fn background(look: &ValueLook, w: f32, h: f32, out: &mut Vec<Prim>) {
    if look.background.alpha() > 0 {
        out.push(rectangle(0.0, 0.0, w, h, look.background));
    }
}

pub fn headline(look: &ValueLook, w: f32, h: f32, shown: &Shown) -> Vec<Prim> {
    let band = TITLE_BAR.min(h);
    let area = (6.0, 0.0, (w - 12.0).max(0.0), band);
    let mut out = vec![rectangle(0.0, 0.0, w, band, TITLE_BAND)];
    if look.show_title {
        out.push(words(
            shown.title,
            area,
            TITLE_SIZE,
            TITLE_INK,
            Align::Start,
            Align::Centre,
        ));
    }
    out.push(words(
        &shown.text(),
        area,
        TITLE_SIZE,
        TITLE_INK,
        Align::End,
        Align::Centre,
    ));
    out
}

pub fn text_box(look: &ValueLook, w: f32, h: f32, shown: &Shown) -> Vec<Prim> {
    let mut out = Vec::new();
    background(look, w, h, &mut out);
    let top = title_bar(look, (w, h), shown, false, &mut out);
    let body = statistics_block(look, shown, (0.0, top, w, h - top), &mut out);
    let text = shown.text();
    out.push(styled(
        look,
        &text,
        body,
        fitting(text.chars().count(), look.size, (body.2, body.3)),
        look.colour,
        (Align::Centre, Align::Centre),
    ));
    out
}

pub fn number(look: &NumberLook, w: f32, h: f32, shown: &Shown) -> Vec<Prim> {
    let text = match (look.show_value, look.unit && !shown.unit.is_empty()) {
        (true, true) => shown.text(),
        (true, false) => shown.number.to_string(),
        (false, true) => shown.unit.to_string(),
        (false, false) => return Vec::new(),
    };
    let place = |align: Align| match align {
        Align::Stretch => Align::Start,
        other => other,
    };
    vec![words(
        &text,
        (0.0, 0.0, w, h),
        look.size,
        look.colour,
        place(look.align),
        place(look.down),
    )]
}

pub fn name(look: &NameLook, w: f32, h: f32, name: &str) -> Vec<Prim> {
    let fit = |align: Align| match align {
        Align::Stretch => Align::Start,
        other => other,
    };
    vec![words(
        name,
        (0.0, 0.0, w, h),
        look.size,
        look.colour,
        fit(look.across),
        fit(look.down),
    )]
}

#[derive(Debug, Clone, PartialEq)]
pub struct BarPlan {
    pub bar: Area,
    pub lit: String,
    pub unlit: String,
    pub prims: Vec<Prim>,
}

pub fn bar(look: &ValueLook, w: f32, h: f32, shown: &Shown, fraction: f32) -> BarPlan {
    const STEP: f32 = 5.0;
    let mut prims = Vec::new();
    let top = title_bar(look, (w, h), shown, false, &mut prims);
    let (x, y, bw, bh) = statistics_block(look, shown, (0.0, top, w, h - top), &mut prims);
    let text = shown.text();
    let border = look.border_width.max(0.0);
    let half = border / 2.0;
    let (outer, commands, bar) = if look.upright {
        let size = fitting(text.chars().count(), look.size, (bw, f32::MAX))
            .min(((bh - 2.0 * BAR_MARGIN) * 0.5 / 1.4).max(1.0));
        let label = if look.bar_value { size * 1.4 } else { 0.0 };
        if look.bar_value {
            prims.push(styled(
                look,
                &text,
                (x, y, bw, label),
                size,
                look.colour,
                (Align::Centre, Align::Centre),
            ));
        }
        let across = look.thickness.min(bw - 2.0 * BAR_MARGIN).max(2.0);
        let outer = (
            x + (bw - across) / 2.0,
            y + label + BAR_MARGIN,
            across,
            (bh - label - 2.0 * BAR_MARGIN).max(2.0),
        );
        let commands = format!(
            "M{half:.1} {half:.1} H{:.1} V{:.1} H{half:.1} Z",
            outer.2 - half,
            outer.3 - half
        );
        let inside = (
            outer.0 + border,
            outer.1 + border,
            (outer.2 - 2.0 * border).max(1.0),
            (outer.3 - 2.0 * border).max(1.0),
        );
        (outer, commands, inside)
    } else {
        let across = look.thickness.min(bh - 2.0 * BAR_MARGIN).max(2.0);
        let outer = (
            x + BAR_MARGIN,
            y + bh - BAR_MARGIN - across,
            (bw - 2.0 * BAR_MARGIN).max(2.0),
            across,
        );
        let room = outer.1 - y;
        let size = fitting(text.chars().count(), look.size, (outer.2, f32::MAX));
        if look.bar_value && room >= size * 0.9 {
            prims.push(styled(
                look,
                &text,
                (outer.0, y, outer.2, room),
                size,
                look.colour,
                (Align::Centre, Align::Centre),
            ));
        }
        let commands = format!(
            "M{half:.1} 0 V{:.1} H{:.1} V0",
            outer.3 - half,
            outer.2 - half
        );
        let inside = (
            outer.0 + border,
            outer.1,
            (outer.2 - 2.0 * border).max(1.0),
            (outer.3 - border).max(1.0),
        );
        (outer, commands, inside)
    };
    if border > 0.0 && look.border.alpha() > 0 {
        prims.push(Prim {
            x: outer.0,
            y: outer.1,
            w: outer.2,
            h: outer.3,
            shape: Shape::Outline(commands),
            fill: None,
            stroke: Some(Brush::Solid(look.border)),
            stroke_width: border,
            radius: 0.0,
            motion: Motion::Still,
        });
    }

    let (mut lit, mut unlit) = (String::new(), String::new());
    if look.steps {
        let length = if look.upright { bar.3 } else { bar.2 };
        let count = (length / STEP).floor().max(1.0) as usize;
        let pitch = length / count as f32;
        let thickness = (pitch - 2.0).max(1.0);
        let lit_count = (fraction.clamp(0.0, 1.0) * count as f32).round() as usize;
        for step in 0..count {
            let (commands, is_lit) = if look.upright {
                let y = step as f32 * pitch;
                (
                    format!("M0 {y:.1} h{:.1} v{thickness:.1} h-{:.1} Z ", bar.2, bar.2),
                    step >= count - lit_count,
                )
            } else {
                let x = step as f32 * pitch;
                (
                    format!(
                        "M{x:.1} 0 h{thickness:.1} v{:.1} h-{thickness:.1} Z ",
                        bar.3
                    ),
                    step < lit_count,
                )
            };
            if is_lit {
                lit.push_str(&commands);
            } else {
                unlit.push_str(&commands);
            }
        }
    }
    BarPlan {
        bar,
        lit,
        unlit,
        prims,
    }
}

fn on_circle(centre: (f32, f32), radius: f32, degrees: f32) -> (f32, f32) {
    let angle = degrees.to_radians();
    (
        centre.0 + radius * angle.sin(),
        centre.1 - radius * angle.cos(),
    )
}

pub fn dial(look: &ValueLook, w: f32, h: f32, shown: &Shown, fraction: Option<f32>) -> Vec<Prim> {
    let mut out = Vec::new();
    background(look, w, h, &mut out);
    let top = title_bar(look, (w, h), shown, true, &mut out);
    let (x, y, bw, mut bh) = statistics_block(look, shown, (0.0, top, w, h - top), &mut out);
    if look.show_title {
        let line = (look.size * 1.3).min(bh * 0.4);
        bh -= line;
        out.push(styled(
            look,
            shown.title,
            (x, y + bh, bw, line),
            look.size,
            look.colour,
            (Align::Centre, Align::Centre),
        ));
    }
    for mut prim in dial_body(look, bw.max(1.0), bh.max(1.0), fraction, shown.statistics) {
        prim.x += x;
        prim.y += y;
        out.push(prim);
    }
    out
}

fn dial_body(
    look: &ValueLook,
    w: f32,
    h: f32,
    fraction: Option<f32>,
    statistics: Option<Statistics>,
) -> Vec<Prim> {
    const THICKNESS: f32 = 8.0;
    const LABEL: f32 = 10.0;
    const MARK: f32 = 4.5;
    let mut out = Vec::new();

    let sweep = look.sweep.clamp(DIAL_SWEEP.0, DIAL_SWEEP.1);
    let half = sweep / 2.0;
    let span = (look.high - look.low).max(f64::MIN_POSITIVE);
    let fraction_of = |value: f64| ((value - look.low) / span) as f32;
    let steps = |step: f32| {
        let step = f64::from(step);
        let count = if step > 0.0 {
            (span / step).round() as usize
        } else {
            0
        };
        (count > 0 && count <= 60)
            .then(|| (0..=count).map(move |index| look.low + step * index as f64))
    };
    let numbers: Vec<(f64, String)> = steps(look.major)
        .map(|values| {
            values
                .map(|value| {
                    let decimals = usize::from(value.fract().abs() > 1e-9);
                    (value, format!("{value:.decimals$}"))
                })
                .collect()
        })
        .unwrap_or_default();
    let widest = numbers
        .iter()
        .map(|(_, text)| text.chars().count())
        .max()
        .unwrap_or(0);
    let (beyond, half_wide, half_high) = if numbers.is_empty() {
        (THICKNESS / 2.0 + MARK, 0.0, 0.0)
    } else {
        (
            THICKNESS / 2.0 + LABEL,
            likely_width(widest, LABEL) / 2.0 + 1.0,
            LABEL * 0.65,
        )
    };
    let (sine, cosine) = (half.to_radians().sin(), half.to_radians().cos());
    let reach = if half >= 90.0 { 1.0 } else { sine };
    let top = beyond + half_high + 1.0;
    let radius = ((w / 2.0 - half_wide - 1.0) / reach - beyond)
        .min((h - 2.0 - top + beyond * cosine - half_high) / (1.0 - cosine))
        .max(4.0);
    let centre = (w / 2.0, top + radius);
    let angle_of = |fraction: f32| -half + fraction.clamp(0.0, 1.0) * sweep;

    let scale = radius + THICKNESS / 2.0;
    let arc = |radius: f32, from: f32, to: f32| {
        let (start, end) = (
            on_circle(centre, radius, from),
            on_circle(centre, radius, to),
        );
        format!(
            "M{:.1} {:.1} A{radius:.1} {radius:.1} 0 {} 1 {:.1} {:.1}",
            start.0,
            start.1,
            u8::from(to - from > 180.0),
            end.0,
            end.1
        )
    };
    let band_width = look.band_width.clamp(1.0, scale * 0.9);
    let first = look.bands.first().copied().unwrap_or(Band {
        to: 0.0,
        colour: Colour::rgb(0x00_00FF),
    });
    let to = fraction_of(f64::from(first.to)).clamp(0.0, 1.0);
    if to > 0.0 {
        out.push(outline(
            w,
            h,
            arc(scale - band_width / 2.0, angle_of(0.0), angle_of(to)),
            first.colour,
            band_width,
        ));
    }
    if look.marker
        && let Some(Statistics {
            lowest, highest, ..
        }) = statistics
    {
        let width = look.marker_width.clamp(1.0, scale * 0.5);
        let middle = scale - band_width / 2.0 - width / 2.0;
        if middle > width / 2.0 {
            let from = angle_of(fraction_of(lowest));
            let to = angle_of(fraction_of(highest)).max(from + 0.5);
            out.push(outline(
                w,
                h,
                arc(middle, from, to),
                look.marker_colour,
                width,
            ));
        }
    }

    let mut marks = String::new();
    let mut mark = |value: f64, length: f32| {
        let angle = angle_of(fraction_of(value));
        let outer = on_circle(centre, scale + length, angle);
        let inner = on_circle(centre, scale, angle);
        let _ = write!(
            marks,
            "M{:.1} {:.1} L{:.1} {:.1} ",
            inner.0, inner.1, outer.0, outer.1
        );
    };
    if let Some(values) = steps(look.minor) {
        values.for_each(|value| mark(value, MARK - 2.0));
    }
    for (value, text) in &numbers {
        mark(*value, MARK);
        let at = on_circle(centre, scale + LABEL, angle_of(fraction_of(*value)));
        out.push(words(
            text,
            (at.0 - 20.0, at.1 - LABEL * 0.75, 40.0, LABEL * 1.5),
            LABEL,
            look.colour,
            Align::Centre,
            Align::Centre,
        ));
    }
    if !marks.is_empty() {
        out.push(outline(w, h, marks, look.colour, 1.0));
    }

    if let Some(fraction) = fraction {
        let angle = angle_of(fraction);
        let tip = on_circle(centre, scale + 1.0, angle);
        let mut inner = radius * 0.35;
        let mut foot = on_circle(centre, inner, angle);
        while foot.1 > h - 2.0 && inner < radius {
            inner += 2.0;
            foot = on_circle(centre, inner, angle);
        }
        let commands = format!("M{:.1} {:.1} L{:.1} {:.1}", foot.0, foot.1, tip.0, tip.1);
        out.push(outline(w, h, commands, look.needle, 2.5));
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChartPlan {
    pub plot: (f32, f32, f32, f32),
    pub low: f64,
    pub high: f64,
    pub y_ticks: Vec<f32>,
    pub prims: Vec<Prim>,
}

pub fn axis_values(low: f64, high: f64, most: usize) -> Vec<f64> {
    let span = high - low;
    if span.is_nan() || span <= 0.0 || most == 0 {
        return Vec::new();
    }
    let rough = span / most as f64;
    let magnitude = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * magnitude)
        .find(|step| span / step <= most as f64)
        .unwrap_or(span);
    if !step.is_finite() || step <= 0.0 {
        return Vec::new();
    }
    let first = (low / step).ceil();
    let mut values: Vec<f64> = Vec::new();
    for index in 0..=most + 1 {
        let value = (first + index as f64) * step;
        if !value.is_finite() || value > high + step * 1e-6 {
            break;
        }
        if values.last().is_some_and(|last| value <= *last) {
            return Vec::new();
        }
        values.push(if value.abs() < step * 1e-9 {
            0.0
        } else {
            value
        });
    }
    values
}

fn axis_text(value: f64, step: f64) -> String {
    let decimals = (0..3)
        .find(|decimals| {
            let scaled = step.abs() * 10f64.powi(*decimals);
            (scaled - scaled.round()).abs() < 1e-6 * scaled.max(1.0)
        })
        .unwrap_or(3) as usize;
    let plain = format!("{value:.decimals$}");
    let (whole, rest) = plain
        .split_once('.')
        .map_or((plain.as_str(), ""), |(whole, rest)| (whole, rest));
    let (sign, digits) = whole
        .strip_prefix('-')
        .map_or(("", whole), |digits| ("-", digits));
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if rest.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{rest}")
    }
}

pub fn chart_range(look: &ValueLook, values: &[Option<f32>]) -> (f64, f64) {
    let measured = values.iter().flatten().map(|value| f64::from(*value)).fold(
        None,
        |known: Option<(f64, f64)>, value| {
            Some(known.map_or((value, value), |(low, high)| {
                (low.min(value), high.max(value))
            }))
        },
    );
    let least = |scale: f64| (scale.abs() * 1e-12).max(0.01);
    let set = (
        look.low,
        look.high
            .max(look.low + least(look.low.abs().max(look.high.abs()))),
    );
    match (look.range, measured) {
        (ChartRange::Manual, Some((lowest, highest))) if look.grow => {
            (set.0.min(lowest), set.1.max(highest))
        }
        (ChartRange::Manual, _) | (_, None) => set,
        (ChartRange::Auto | ChartRange::AtLeast, Some((lowest, highest))) => {
            let smallest = match look.range {
                ChartRange::AtLeast => look.smallest,
                _ => 1.0,
            };
            let middle = (lowest + highest) / 2.0;
            let reach = ((highest - lowest) / 2.0 * 1.06)
                .max(smallest)
                .max(least(middle) / 2.0);
            (middle - reach, middle + reach)
        }
    }
}

pub fn chart(
    look: &ValueLook,
    w: f32,
    h: f32,
    shown: &Shown,
    values: &[Option<f32>],
    x_labels: &[(f32, String)],
) -> ChartPlan {
    let mut prims = Vec::new();
    let label_colour = look.axis_text.unwrap_or_else(|| look.colour.faded(0.85));
    let label_size = look.axis_size;
    let (low, high) = chart_range(look, values);

    let top = title_bar(look, (w, h), shown, true, &mut prims);
    let (x, y, bw, bh) = statistics_block(look, shown, (0.0, top, w, h - top), &mut prims);
    let x_row = if look.x_axis && look.x_labels && bh > 70.0 {
        label_size * 1.4 + 2.0
    } else {
        0.0
    };
    let plot_y = y + 6.0;
    let plot_h = (bh - 6.0 - x_row - 4.0).max(2.0);

    let most = (plot_h / (label_size * 2.4)).floor().clamp(1.0, 8.0) as usize;
    let numbered = look.y_axis && look.y_labels && bw > 100.0;
    let ticks = axis_values(low, high, most);
    let step = ticks.get(1).map_or(1.0, |second| second - ticks[0]);
    let texts: Vec<String> = if numbered {
        ticks.iter().map(|value| axis_text(*value, step)).collect()
    } else {
        Vec::new()
    };
    let widest = texts
        .iter()
        .map(|text| text.chars().count())
        .max()
        .unwrap_or(0);
    let plot_x = if numbered {
        x + (widest as f32 + 2.0) * label_size * 0.55 + 4.0
    } else {
        x
    };
    let plot_w = (x + bw - plot_x - 6.0).max(2.0);

    let mut y_ticks = Vec::new();
    for (index, value) in ticks.iter().enumerate() {
        let fraction = ((value - low) / (high - low)) as f32;
        if !(0.0..=1.0).contains(&fraction) {
            continue;
        }
        y_ticks.push(fraction);
        let Some(text) = texts.get(index) else {
            continue;
        };
        let y = plot_y + (1.0 - fraction) * plot_h;
        prims.push(styled(
            look,
            &format!("{text} -"),
            (x, y - label_size, plot_x - x - 1.0, label_size * 2.0),
            label_size,
            label_colour,
            (Align::End, Align::Centre),
        ));
    }
    if x_row > 0.0 {
        let mut free_from = x;
        for (fraction, text) in x_labels {
            let width = likely_width(text.chars().count(), label_size) + 4.0;
            let left = plot_x + fraction * plot_w - width / 2.0;
            if left < free_from || left + width > x + bw {
                continue;
            }
            free_from = left + width + label_size * 0.5;
            prims.push(styled(
                look,
                text,
                (left, plot_y + plot_h + 2.0, width, x_row),
                label_size,
                label_colour,
                (Align::Centre, Align::Start),
            ));
        }
    }
    ChartPlan {
        plot: (plot_x, plot_y, plot_w, plot_h),
        low,
        high,
        y_ticks,
        prims,
    }
}

pub fn statistics(values: &[Option<f32>]) -> Option<Statistics> {
    let first = values.iter().position(Option::is_some)?;
    let (mut lowest, mut highest, mut sum, mut count) = (f64::MAX, f64::MIN, 0.0, 0_usize);
    for value in values.iter().flatten() {
        let value = f64::from(*value);
        lowest = lowest.min(value);
        highest = highest.max(value);
        sum += value;
        count += 1;
    }
    Some(Statistics {
        highest,
        lowest,
        average: sum / count as f64,
        seconds: u32::try_from(values.len() - first).unwrap_or(u32::MAX),
    })
}
