use coldplate_ipc::i18n::{tr, tr_later, tr_static, trc_static, trf};

use super::super::props::{
    button_row, choice_row, colour_row, heading_row, number_row, picker_row, refusing, switch_row,
    tab_row, text_row, with_slider,
};
use super::{
    Kept, RING_DECIMALS, chosen_weight, decimals_choice, decimals_from, own_words, weight_row,
};
use crate::PropRow;
use crate::pages::model::{
    ControlFace, LOG_CHART_REFRESH, RING_SWEEP, RingLook, SERIES, ring_place, ring_place_shown,
    whole_degrees,
};
use crate::pages::palette::Colour;
use crate::pages::ring::{Blend, Cap, Stop};

const RING_TYPED_MOST: f64 = 100_000.0;

fn cap_names() -> [&'static str; 3] {
    [
        trc_static("ring end", "Round"),
        // i18n: the ends of a ring
        tr_static("Flat"),
        // i18n: the ends of a ring
        tr_static("Pointed"),
    ]
}
const UNIT_PLACES: [&str; 2] = [
    // i18n: where a ring's unit stands
    tr_later("Beside the value"),
    // i18n: where a ring's unit stands
    tr_later("Below the value"),
];
pub(super) const REFRESHES: [(u32, &str); 6] = [
    // i18n: how often a chart is read anew: every five minutes
    (300, tr_later("5m")),
    (600, tr_later("10m")),
    (1800, tr_later("30m")),
    // i18n: how often a chart is read anew: every hour
    (3600, tr_later("1h")),
    (28_800, tr_later("8h")),
    // i18n: how often a chart is read anew: once a day
    (86_400, tr_later("1d")),
];

struct Typed<'a> {
    text: &'a str,
}

impl Typed<'_> {
    fn number(&self) -> Option<f64> {
        self.text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
    }

    fn hundredths(&self) -> Option<f64> {
        self.number().map(|value| value / 100.0)
    }

    fn on(&self) -> bool {
        self.text.trim() == "1"
    }

    fn colour(&self) -> Option<Colour> {
        Colour::parse(self.text)
    }

    fn choice(&self) -> Option<usize> {
        self.text.trim().parse().ok()
    }
}

pub(super) fn stop_rows(
    rows: &mut Vec<PropRow>,
    prefix: &str,
    stops: &[Stop],
    label: fn(usize) -> String,
    fewest: usize,
    (add, remove): (&str, fn(usize) -> String),
) {
    for (index, stop) in stops.iter().enumerate() {
        let number = index + 1;
        let named = if prefix == "track" {
            // i18n: {0} numbers a colour of the part of a ring that is not filled
            trf("Rest colour {0}", &[&number])
        } else {
            trf("Colour {0}", &[&number])
        };
        rows.push(number_row(
            &format!("{prefix}{index}-at"),
            &label(index + 1),
            stop.at,
            100,
            2,
            (-1.0e6, 1.0e6),
        ));
        rows.push(colour_row(
            &format!("{prefix}{index}-colour"),
            &named,
            stop.colour,
        ));
        if stops.len() > fewest {
            rows.push(button_row(
                &format!("{prefix}{index}-remove"),
                &remove(index + 1),
            ));
        }
    }
    rows.push(button_row(&format!("{prefix}-add"), add));
}

pub(super) fn colour_buttons() -> (String, fn(usize) -> String) {
    (tr("Add a Colour"), |number| {
        // i18n: a button: {0} is the number of a colour in the list above it
        trf("Remove Colour {0}", &[&number])
    })
}

fn next_place(stops: &[Stop], (low, high): (f64, f64)) -> f64 {
    let mut taken: Vec<f64> = stops.iter().map(|stop| stop.at).collect();
    taken.sort_by(f64::total_cmp);
    let Some(greatest) = taken.last().copied().filter(|greatest| *greatest >= high) else {
        return high;
    };
    taken.insert(0, low.min(greatest));
    taken.sort_by(f64::total_cmp);
    let widest = taken
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
        .filter(|(below, above)| above - below > 0.02);
    let place = widest.map_or(greatest + 1.0, |(below, above)| f64::midpoint(below, above));
    (place * 100.0).round() / 100.0
}

fn next_colour(stops: &[Stop], first: Colour) -> Colour {
    let opaque = |colour: Colour| colour.0 | 0xFF00_0000;
    let Some(like) = stops.last() else {
        return first;
    };
    let new = SERIES
        .iter()
        .find(|offered| {
            stops
                .iter()
                .all(|stop| opaque(stop.colour) != opaque(**offered))
        })
        .copied()
        .unwrap_or(SERIES[stops.len() % SERIES.len()]);
    Colour(new.0 & 0x00FF_FFFF | u32::from(like.colour.alpha()) << 24)
}

pub(super) fn set_stop(
    stops: &mut Vec<Stop>,
    prefix: &str,
    key: &str,
    text: &str,
    range: (f64, f64),
    first: Colour,
) -> bool {
    let Some(rest) = key.strip_prefix(prefix) else {
        return false;
    };
    if rest == "-add" {
        let at = next_place(stops, range);
        let colour = next_colour(stops, first);
        let place = stops
            .iter()
            .position(|stop| stop.at > at)
            .unwrap_or(stops.len());
        stops.insert(place, Stop { at, colour });
        return true;
    }
    let Some((index, what)) = rest
        .split_once('-')
        .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
        .filter(|(index, _)| *index < stops.len())
    else {
        return false;
    };
    let typed = Typed { text };
    let stop = &mut stops[index];
    match what {
        "at" => stop.at = typed.hundredths().unwrap_or(stop.at),
        "colour" => stop.colour = typed.colour().unwrap_or(stop.colour),
        "remove" => {
            stops.remove(index);
        }
        _ => return false,
    }
    true
}

const RING_PLACES: (f64, f64) = (-2024.0, 1976.0);

fn position_row(key: &str, offset: f32) -> PropRow {
    number_row(
        key,
        // i18n: where a text of a ring stands from top to bottom: 0 is a little below its middle
        &tr("Position"),
        f64::from(ring_place_shown(offset)),
        1,
        0,
        RING_PLACES,
    )
}

pub(super) fn ring_rows(look: &RingLook, rows: &mut Vec<PropRow>) {
    rows.push(heading_row(&tr("Value")));
    rows.push(choice_row(
        "decimals",
        &tr("Decimal places"),
        &RING_DECIMALS.map(tr_static),
        decimals_choice(look.decimals).min(RING_DECIMALS.len() - 1),
    ));
    rows.push(number_row(
        "low",
        &tr("From"),
        look.low,
        100,
        2,
        (-1.0e6, 1.0e6),
    ));
    rows.push(number_row(
        "high",
        &tr("To"),
        look.high,
        100,
        2,
        (-1.0e6, 1.0e6),
    ));
    rows.push(switch_row(
        "fixed-on",
        // i18n: a switch: the ring shows a number set here instead of the value
        &tr("Show a number of its own"),
        look.fixed.is_some(),
    ));
    if let Some(fixed) = look.fixed {
        rows.push(number_row(
            "fixed",
            &tr("Number shown"),
            fixed,
            100,
            2,
            (-1.0e6, 1.0e6),
        ));
    }
    rows.push(switch_row(
        "animate",
        // i18n: a switch: the ring moves to a new value instead of jumping
        &tr("Move to a new value"),
        look.animate,
    ));
    if look.animate {
        rows.push(number_row(
            "speed",
            // i18n: how fast a ring moves to a new value, from 1 to 10
            &tr("Speed of the movement"),
            f64::from(look.speed),
            1,
            0,
            (1.0, 10.0),
        ));
    }

    rows.push(tab_row(&tr("Texts")));
    rows.push(heading_row(&tr("Name")));
    rows.push(switch_row(
        "show-title",
        &tr("Show the name"),
        look.show_title,
    ));
    rows.push(switch_row(
        "auto-title",
        // i18n: a switch: a ring takes its name from its data source
        &tr("Automatic title"),
        look.title.is_none(),
    ));
    if let Some(title) = &look.title {
        rows.push(text_row("title", &tr("Own name"), title));
    }
    rows.push(number_row(
        "title-size",
        &tr("Name font size"),
        f64::from(look.title_size),
        1,
        0,
        (6.0, 200.0),
    ));
    rows.push(weight_row(
        "title-weight",
        &tr("Name font weight"),
        look.title_weight,
    ));
    rows.push(colour_row(
        "title-colour",
        &tr("Name colour"),
        look.title_colour,
    ));
    rows.push(position_row("title-offset", look.title_offset));

    rows.push(heading_row(&tr("Value")));
    rows.push(switch_row(
        "show-value",
        &tr("Show the value"),
        look.show_value,
    ));
    rows.push(number_row(
        "value-size",
        &tr("Value font size"),
        f64::from(look.value_size),
        1,
        0,
        (6.0, 200.0),
    ));
    rows.push(weight_row(
        "value-weight",
        &tr("Value font weight"),
        look.value_weight,
    ));
    rows.push(colour_row(
        "value-colour",
        &tr("Value colour"),
        look.value_colour,
    ));
    rows.push(position_row("value-offset", look.value_offset));
    rows.push(switch_row(
        "show-unit",
        &tr("Show the unit"),
        look.show_unit,
    ));
    rows.push(switch_row(
        "auto-unit",
        // i18n: a switch: a ring takes the unit from its data source
        &tr("Use units from data source"),
        look.unit.is_none(),
    ));
    if let Some(unit) = &look.unit {
        // i18n: a unit typed in for a ring
        rows.push(text_row("unit", &tr("Own unit"), unit));
    }
    rows.push(number_row(
        "unit-size",
        &tr("Unit font size"),
        f64::from(look.unit_size),
        1,
        0,
        (6.0, 200.0),
    ));
    rows.push(weight_row(
        "unit-weight",
        &tr("Unit font weight"),
        look.unit_weight,
    ));
    rows.push(colour_row(
        "unit-colour",
        &tr("Unit colour"),
        look.unit_colour,
    ));
    rows.push(choice_row(
        "unit-below",
        &tr("Unit"),
        &UNIT_PLACES.map(tr_static),
        usize::from(look.unit_below),
    ));
    rows.push(number_row(
        "unit-gap",
        // i18n: the room between a ring's value and its unit, in pixels
        &tr("Distance to the value"),
        f64::from(look.unit_gap),
        1,
        0,
        (-100.0, 200.0),
    ));

    rows.push(heading_row(&tr("Range")));
    rows.push(switch_row(
        "show-range",
        &tr("Write the range"),
        look.show_range,
    ));
    rows.push(number_row(
        "range-size",
        &tr("Range font size"),
        f64::from(look.range_size),
        1,
        0,
        (6.0, 200.0),
    ));
    rows.push(weight_row(
        "range-weight",
        &tr("Range font weight"),
        look.range_weight,
    ));
    rows.push(colour_row(
        "range-colour",
        &tr("Range colour"),
        look.range_colour,
    ));
    rows.push(position_row("range-offset", look.range_offset));
    rows.push(number_row(
        "range-gap",
        // i18n: the room between the two ends of a ring's range, in pixels
        &tr("Distance between the ends"),
        f64::from(look.range_gap),
        1,
        0,
        (0.0, 1000.0),
    ));

    // i18n: a tab in the settings of a ring: its shape and colours
    rows.push(tab_row(&tr("Visualisation")));
    rows.push(number_row(
        "thickness",
        &tr("Thickness"),
        f64::from(look.thickness),
        1,
        0,
        (1.0, 100.0),
    ));
    rows.push(with_slider(
        number_row(
            "start",
            &tr("Starts at (°)"),
            f64::from(look.start),
            1,
            0,
            (-360.0, 360.0),
        ),
        360.0,
    ));
    rows.push(refusing(with_slider(
        number_row(
            "sweep",
            &tr("Angle"),
            f64::from(look.sweep),
            1,
            0,
            (f64::from(RING_SWEEP.0), RING_TYPED_MOST),
        ),
        f64::from(RING_SWEEP.1),
    )));
    rows.push(picker_row(
        "cap",
        // i18n: what the ends of a ring look like
        &tr("Ends"),
        &cap_names(),
        Cap::ALL
            .iter()
            .position(|cap| *cap == look.cap)
            .unwrap_or(0),
    ));
    let single = look.blend == Blend::Single;
    rows.push(switch_row(
        "single-colour",
        // i18n: a switch: the whole ring has the colour of its value
        &tr("Single colour"),
        single,
    ));
    if !single {
        rows.push(switch_row(
            "gradient",
            // i18n: a switch: each colour of a ring passes smoothly into the next
            &tr("Show colour gradient"),
            look.blend == Blend::Gradient,
        ));
    }
    let (add, remove) = colour_buttons();
    stop_rows(
        rows,
        "stop",
        &look.foreground(),
        // i18n: {0} numbers a colour of a ring; the row holds the value it belongs to
        |number| trf("Colour {0} at", &[&number]),
        1,
        (&add, remove),
    );
    rows.push(switch_row(
        "show-track",
        &tr("Show the rest of the ring"),
        look.show_track,
    ));
    if look.show_track {
        let track = if look.track_stops.is_empty() {
            vec![Stop {
                at: look.low,
                colour: look.track,
            }]
        } else {
            look.track_stops.clone()
        };
        stop_rows(
            rows,
            "track",
            &track,
            // i18n: {0} numbers a colour of the rest of a ring, the part the value
            // i18n: has not reached; the row holds the value it belongs to
            |number| trf("Rest colour {0} at", &[&number]),
            1,
            (&tr("Add a Colour for the Rest"), |number| {
                // i18n: a button: {0} numbers a colour of the rest of a ring
                trf("Remove Rest Colour {0}", &[&number])
            }),
        );
    }
}

pub(super) fn set_ring(look: &mut RingLook, key: &str, text: &str, kept: &mut Kept) {
    let typed = Typed { text };
    let size = |current: f32| {
        typed
            .number()
            .map_or(current, |size| size.clamp(6.0, 200.0) as f32)
    };
    let offset = |current: f32| {
        typed.number().map_or(current, |shown| {
            ring_place(shown.clamp(RING_PLACES.0, RING_PLACES.1) as f32)
        })
    };
    match key {
        "show-title" => look.show_title = typed.on(),
        "auto-title" => own_words(&mut look.title, &mut kept.title, !typed.on()),
        "title" => look.title = Some(text.trim().chars().take(60).collect()),
        "decimals" => look.decimals = typed.choice().and_then(decimals_from),
        "fixed-on" => look.fixed = typed.on().then_some(look.fixed.unwrap_or(look.low)),
        "fixed" => {
            if look.fixed.is_some() {
                look.fixed = typed.hundredths().or(look.fixed);
            }
        }
        "animate" => look.animate = typed.on(),
        "speed" => {
            look.speed = typed
                .number()
                .map_or(look.speed, |speed| speed.clamp(1.0, 10.0) as f32);
        }
        "show-value" => look.show_value = typed.on(),
        "value-size" => look.value_size = size(look.value_size),
        "value-weight" => look.value_weight = chosen_weight(typed.choice(), look.value_weight),
        "value-colour" => look.value_colour = typed.colour().unwrap_or(look.value_colour),
        "value-offset" => look.value_offset = offset(look.value_offset),
        "show-unit" => look.show_unit = typed.on(),
        "auto-unit" => own_words(&mut look.unit, &mut kept.unit, !typed.on()),
        "unit" => look.unit = Some(text.trim().chars().take(20).collect()),
        "unit-size" => look.unit_size = size(look.unit_size),
        "unit-weight" => look.unit_weight = chosen_weight(typed.choice(), look.unit_weight),
        "unit-colour" => look.unit_colour = typed.colour().unwrap_or(look.unit_colour),
        "unit-below" => look.unit_below = typed.choice() == Some(1),
        "unit-gap" => {
            look.unit_gap = typed
                .number()
                .map_or(look.unit_gap, |gap| gap.clamp(-100.0, 200.0) as f32);
        }
        "title-size" => look.title_size = size(look.title_size),
        "title-weight" => look.title_weight = chosen_weight(typed.choice(), look.title_weight),
        "title-colour" => look.title_colour = typed.colour().unwrap_or(look.title_colour),
        "title-offset" => look.title_offset = offset(look.title_offset),
        "low" => look.low = typed.hundredths().unwrap_or(look.low),
        "high" => look.high = typed.hundredths().unwrap_or(look.high),
        "show-range" => look.show_range = typed.on(),
        "range-size" => look.range_size = size(look.range_size),
        "range-weight" => look.range_weight = chosen_weight(typed.choice(), look.range_weight),
        "range-colour" => look.range_colour = typed.colour().unwrap_or(look.range_colour),
        "range-offset" => look.range_offset = offset(look.range_offset),
        "range-gap" => {
            look.range_gap = typed
                .number()
                .map_or(look.range_gap, |gap| gap.clamp(0.0, 1000.0) as f32);
        }
        "thickness" => {
            look.thickness = typed
                .number()
                .map_or(look.thickness, |t| t.clamp(1.0, 100.0) as f32);
        }
        "start" => look.start = typed.number().map_or(look.start, |angle| angle as f32),
        "sweep" => {
            look.sweep = typed.number().map_or(look.sweep, |angle| {
                whole_degrees(angle, RING_SWEEP, look.sweep)
            });
        }
        "cap" => {
            if let Some(cap) = typed.choice().and_then(|choice| Cap::ALL.get(choice)) {
                look.cap = *cap;
            }
        }
        "single-colour" => {
            if typed.on() {
                kept.steps = look.blend == Blend::Steps;
                look.blend = Blend::Single;
            } else if look.blend == Blend::Single {
                look.blend = if kept.steps {
                    Blend::Steps
                } else {
                    Blend::Gradient
                };
            }
        }
        "gradient" => {
            look.blend = if typed.on() {
                Blend::Gradient
            } else {
                Blend::Steps
            }
        }
        "show-track" => look.show_track = typed.on(),
        _ => {
            let range = (look.low, look.high);
            let mut stops = look.foreground();
            if set_stop(&mut stops, "stop", key, text, range, look.colour) {
                look.stops = stops;
                return;
            }
            let mut track = if look.track_stops.is_empty() {
                vec![Stop {
                    at: look.low,
                    colour: look.track,
                }]
            } else {
                look.track_stops.clone()
            };
            if set_stop(&mut track, "track", key, text, range, look.track) {
                look.track_stops = track;
            }
        }
    }
}

pub(super) fn face_font_rows(face: &ControlFace, rows: &mut Vec<PropRow>) {
    rows.push(heading_row(&tr("Font")));
    rows.push(number_row(
        "size",
        &tr("Font size"),
        f64::from(face.size),
        1,
        0,
        (6.0, 200.0),
    ));
    rows.push(weight_row("weight", &tr("Font weight"), face.weight));
    rows.push(colour_row("colour", &tr("Text colour"), face.colour));
}

pub(super) fn face_rows(face: &ControlFace, rows: &mut Vec<PropRow>) {
    rows.push(switch_row(
        "show-icon",
        &tr("Show the icon"),
        face.show_icon,
    ));
    if face.show_icon {
        rows.push(number_row(
            "icon-size",
            &tr("Icon size"),
            f64::from(face.icon_size),
            1,
            0,
            (8.0, 200.0),
        ));
    }
    rows.push(switch_row(
        "show-name",
        &tr("Show the name"),
        face.show_name,
    ));
    rows.push(switch_row(
        "show-value",
        &tr("Show the value"),
        face.show_value,
    ));
}

pub(super) fn set_face(face: &mut ControlFace, key: &str, text: &str) -> bool {
    let typed = Typed { text };
    match key {
        "show-icon" => face.show_icon = typed.on(),
        "icon-size" => {
            face.icon_size = typed
                .number()
                .map_or(face.icon_size, |size| size.clamp(8.0, 200.0) as f32);
        }
        "show-name" => face.show_name = typed.on(),
        "show-value" => face.show_value = typed.on(),
        "size" => {
            face.size = typed
                .number()
                .map_or(face.size, |size| size.clamp(6.0, 200.0) as f32);
        }
        "weight" => face.weight = chosen_weight(typed.choice(), face.weight),
        "colour" => face.colour = typed.colour().unwrap_or(face.colour),
        _ => return false,
    }
    true
}

fn interval_text(seconds: u32) -> String {
    let parts = [
        (seconds / 86_400, "d"),
        (seconds / 3_600 % 24, "h"),
        (seconds / 60 % 60, "m"),
        (seconds % 60, "s"),
    ];
    let first = parts.iter().position(|(count, _)| *count > 0).unwrap_or(3);
    let parts = &parts[first..];
    let texts: Vec<String> = parts
        .iter()
        .enumerate()
        .filter(|(place, (count, _))| *place < 2 || *count > 0)
        .map(|(_, (count, unit))| format!("{count}{unit}"))
        .collect();
    texts.join(" ")
}

fn typed_interval(text: &str, old: u32) -> Option<u32> {
    let text = text.trim().to_lowercase();
    if let Some((way @ ("up" | "down"), by)) = text.split_once(' ') {
        let by = by.parse::<u32>().ok()?.saturating_mul(60);
        return Some(if way == "up" {
            old.saturating_add(by)
        } else {
            old.saturating_sub(by)
        });
    }
    if let Ok(seconds) = text.parse::<u32>() {
        return Some(seconds);
    }
    let mut total = 0_u32;
    let mut number = String::new();
    let mut parted = false;
    for letter in text.chars() {
        if letter.is_whitespace() {
            parted = !number.is_empty();
            continue;
        }
        if letter.is_ascii_digit() {
            if parted {
                return None;
            }
            number.push(letter);
            continue;
        }
        let unit = match letter {
            'd' => 86_400,
            'h' => 3_600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        let count: u32 = std::mem::take(&mut number).parse().ok()?;
        parted = false;
        total = total.checked_add(count.checked_mul(unit)?)?;
    }
    (number.is_empty() && total > 0).then_some(total)
}

pub(super) fn log_chart_rows(refresh: u32, rows: &mut Vec<PropRow>) {
    let names: Vec<&str> = REFRESHES.iter().map(|(_, name)| tr_static(name)).collect();
    rows.push(choice_row(
        "refresh-preset",
        // i18n: how often a saved chart on a page is read anew from its log
        &tr("Refresh interval"),
        &names,
        REFRESHES
            .iter()
            .position(|(seconds, _)| *seconds == refresh)
            .unwrap_or(usize::MAX),
    ));
    rows.push(PropRow {
        kind: 15,
        ..text_row("refresh", &tr("Refresh interval"), &interval_text(refresh))
    });
}

pub(super) fn log_chart_background(background: bool) -> PropRow {
    switch_row(
        "background",
        // i18n: a switch: a saved chart on a page stands on a card of its own
        &tr("Background"),
        background,
    )
}

pub(super) fn set_log_chart(refresh: &mut u32, background: &mut bool, key: &str, text: &str) {
    let typed = Typed { text };
    match key {
        "refresh-preset" => {
            if let Some((seconds, _)) = typed.choice().and_then(|choice| REFRESHES.get(choice)) {
                *refresh = *seconds;
            }
        }
        "refresh" => {
            let (shortest, longest) = LOG_CHART_REFRESH;
            if let Some(seconds) = typed_interval(text, *refresh) {
                *refresh = seconds.clamp(shortest, longest);
            }
        }
        "background" => *background = typed.on(),
        _ => {}
    }
}
