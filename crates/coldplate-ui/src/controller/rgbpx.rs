use std::rc::Rc;

use coldplate_ipc::i18n::{tr, tr_static, trc, trf};
use coldplate_ipc::rgbpx::{
    BySource,
    Control::{Colour as Fixed, Colours, Limits, Slider, Switch},
    Driven, INTENSITY, ROTATION, SPEED, SourceCurve, by_source, controls, random_replaces_colours,
};
use coldplate_ipc::values;
use coldplate_ipc::{Edge, FanOverride, Request, ScreenArea, SoundSource, Unit};
use coldplate_proto::octo::{
    CURVE_LIMIT, Effect, FIRST_STRIP_CHANNEL, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE, Hsv,
    LED_SOURCE_NONE, LedController, LedField, LedRecord, MAX_NAME_LEN, NameSlot, STRIP_COUNT,
    STRIP_LEDS, Setting, SoftwareSensor, controllers_of, strip_of,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::props::{
    button_row, colour_row, heading_row, linked_row, note_row, number_row, picker_row, scale_row,
    slider_row, switch_row, text_row,
};
use super::{Awaiting, Controller, sync, sync_props};
use crate::pages::palette::Colour;
use crate::{LedBar, Octo, PropRow, SourceChoice, StripRow};

mod foreign;
mod layout;
mod panel;
pub(super) mod preview;
pub(super) use foreign::{code_name, foreign_note};

#[derive(Default)]
pub(super) struct Rgbpx {
    selected: Option<LedController>,
    span_before_effect: Option<(LedController, (i16, i16))>,
    panel: Option<panel::PanelEdit>,
    pub(super) override_open: Option<usize>,
    draft: Option<(usize, FanOverride)>,
    linking: bool,
    link_scale: bool,
    pub(super) picking: bool,
    strip_rows: Rc<VecModel<StripRow>>,
    bars: Rc<VecModel<LedBar>>,
    room: Rc<VecModel<bool>>,
    lanes: Rc<VecModel<i32>>,
    settings: Rc<VecModel<PropRow>>,
    columns: layout::Columns,
    sources: Rc<VecModel<SourceChoice>>,
    preview: Rc<VecModel<slint::Color>>,
    override_settings: Rc<VecModel<PropRow>>,
}

impl Rgbpx {
    pub(super) fn attach(&self, octo: &Octo<'_>) {
        octo.set_strip_rows(ModelRc::from(self.strip_rows.clone()));
        octo.set_led_bars(ModelRc::from(self.bars.clone()));
        octo.set_strip_has_room(ModelRc::from(self.room.clone()));
        octo.set_strip_lanes(ModelRc::from(self.lanes.clone()));
        octo.set_led_settings(ModelRc::from(self.settings.clone()));
        self.columns.attach(octo);
        octo.set_led_sources(ModelRc::from(self.sources.clone()));
        octo.set_led_preview(ModelRc::from(self.preview.clone()));
        octo.set_strip_override_settings(ModelRc::from(self.override_settings.clone()));
    }
}

pub(super) fn row_value(row: &PropRow) -> Option<String> {
    Some(match row.kind {
        1 | 12 if row.scale == 10 => format!("{:.1}", f64::from(row.number) / 10.0),
        1 | 12 => row.number.to_string(),
        3 => {
            if row.on {
                tr("On")
            } else {
                tr("Off")
            }
        }
        4 => row.text.to_string(),
        8 => row.choices.row_data(row.choice as usize)?.to_string(),
        _ => return None,
    })
}

pub(super) fn effect_changes(
    old: &[PropRow],
    new: &[PropRow],
    compare: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut details = Vec::new();
    for row in new {
        let Some(value) = row_value(row) else {
            continue;
        };
        let from = old
            .iter()
            .find(|r| r.key == row.key && compare(&row.key))
            .and_then(row_value);
        match from {
            Some(was) if was == value => (),
            Some(was) => details.push(trf("{0}  {1} → {2}", &[&row.label, &was, &value])),
            None => details.push(trf("{0}  {1}", &[&row.label, &value])),
        }
    }
    details
}

pub(super) fn label(text: &str) -> String {
    if text == SPEED {
        trc("LED effect", "Speed")
    } else {
        tr(text)
    }
}

pub(super) fn effect_name(effect: Effect) -> &'static str {
    match effect {
        Effect::RotatingRainbow => tr_static("Rotating rainbow"),
        Effect::SwipingRainbow => tr_static("Swiping rainbow"),
        Effect::SingleColour => tr_static("Single colour"),
        Effect::Breathing => tr_static("Breathing"),
        Effect::ColourShift => tr_static("Colour shift"),
        Effect::ColourChange => tr_static("Colour change"),
        Effect::Blinking => tr_static("Blinking"),
        Effect::ColourSequence => tr_static("Colour sequence"),
        Effect::Sequence => tr_static("Sequence"),
        Effect::Scanner => tr_static("Scanner"),
        Effect::Laser => tr_static("Laser"),
        Effect::Wave => tr_static("Wave"),
        Effect::Flame => tr_static("Flame"),
        Effect::Rain => tr_static("Rain"),
        Effect::Snowfall => tr_static("Snowfall"),
        Effect::Stardust => tr_static("Stardust"),
        Effect::ColourSwitch => tr_static("Colour switch"),
        Effect::BarGraph => tr_static("Bar graph"),
        Effect::SoundBars => tr_static("Sound bars"),
        Effect::SoundFlash => tr_static("Sound flash"),
        Effect::SoundSlider => tr_static("Sound slider"),
        Effect::SoundShift => tr_static("Sound shift"),
        Effect::Ambient => "AMBIENTpx",
        Effect::ColourGradient => tr_static("Colour gradient"),
    }
}

pub(super) fn effect_description(effect: Effect) -> &'static str {
    match effect {
        Effect::RotatingRainbow => tr_static("All the colours of the rainbow run along the LEDs."),
        Effect::SwipingRainbow => {
            tr_static("A point of light sweeps along the LEDs over a colour that changes.")
        }
        Effect::SingleColour => tr_static("Every LED in one colour."),
        Effect::Breathing => tr_static("One colour grows brighter and darker in turn."),
        Effect::ColourShift => tr_static("The colour moves slowly round the colour wheel."),
        Effect::ColourChange => tr_static("All LEDs go from one of the colours to the next."),
        Effect::Blinking => tr_static("The LEDs flash in the colours, over a background."),
        Effect::ColourSequence => tr_static("The colours follow one another along the LEDs."),
        Effect::Sequence => tr_static("The LEDs light up one after the other, colour by colour."),
        Effect::Scanner => tr_static("A band of light runs back and forth."),
        Effect::Laser => tr_static("A short, sharp band of light shoots along the LEDs."),
        Effect::Wave => tr_static("Waves of colour roll along the LEDs."),
        Effect::Flame => tr_static("The LEDs flicker like a fire."),
        Effect::Rain => tr_static("Drops of light fall along the LEDs."),
        Effect::Snowfall => tr_static("Flakes of light drift down the LEDs."),
        Effect::Stardust => tr_static("Points of light sparkle here and there."),
        Effect::ColourSwitch => {
            tr_static("All LEDs take the colour of the part the data source is in.")
        }
        Effect::BarGraph => tr_static("A bar as long as the data source is high."),
        Effect::SoundBars => tr_static("A bar as loud as the sound of the computer."),
        Effect::SoundFlash => tr_static("Flashes with the sound of the computer."),
        Effect::SoundSlider => tr_static("Light slides along with the sound of the computer."),
        Effect::SoundShift => tr_static("The colours shift with the sound of the computer."),
        Effect::Ambient => tr_static("The colours of the computer's screen."),
        Effect::ColourGradient => {
            tr_static("A gradient through the colours, set by the data source.")
        }
    }
}

fn switch_label(driven: Driven) -> &'static str {
    match driven {
        Driven::Speed => tr_static("Control the speed by the data source"),
        Driven::Rotation => tr_static("Control the rotation by the data source"),
        Driven::Intensity => tr_static("Control the intensity by the data source"),
        Driven::Brightness => tr_static("Control the brightness by the data source"),
        Driven::Saturation => tr_static("Control the saturation by the data source"),
    }
}

fn output_label(driven: Driven) -> &'static str {
    match driven {
        Driven::Speed | Driven::Rotation => tr_static("Speed there in %"),
        Driven::Intensity => tr_static("Intensity there in %"),
        Driven::Brightness => tr_static("Brightness there in %"),
        Driven::Saturation => tr_static("Saturation there in %"),
    }
}

/// The slider that has no effect while the data source controls the same thing.
fn replaced_slider(driven: Driven) -> Option<&'static str> {
    match driven {
        Driven::Speed => Some(SPEED),
        Driven::Rotation => Some(ROTATION),
        Driven::Intensity => Some(INTENSITY),
        Driven::Brightness | Driven::Saturation => None,
    }
}

/// A source with another unit than the last one starts both curves at its usual range.
/// `before` is the range of the source this controller had before its effect changed.
fn choose_source(
    record: &mut LedRecord,
    raw: i32,
    before: Option<(i16, i16)>,
    span: impl Fn(i32) -> (i16, i16),
) {
    let last = match i32::from(record.source) {
        LED_SOURCE_NONE => before,
        old => Some(span(old)),
    };
    record.source = raw as u16;
    if raw == LED_SOURCE_NONE {
        record.flags &= !((FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE) as u16);
    } else if last == Some(span(raw)) {
        return;
    }
    let (from, to) = span(raw);
    for curve in [&mut record.speed, &mut record.brightness] {
        (curve.from, curve.to) = (from, to);
    }
}

const SOURCES: std::ops::RangeInclusive<i32> = 0..=36;

pub(super) fn shown_colour(colour: Hsv) -> Colour {
    let (red, green, blue) = colour.to_rgb();
    Colour::rgb(u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue))
}

fn brightness_tenths(raw: u8) -> f64 {
    (f64::from(raw) * 1000.0 / 255.0).round() / 10.0
}

fn brightness_raw(percent: f64) -> i32 {
    (percent * 2.55 + 1e-9).floor().clamp(0.0, 255.0) as i32
}

fn sound_parts(
    record: &LedRecord,
    effect: Effect,
    rows: &mut Vec<PropRow>,
    picker: impl Fn(usize) -> Option<PropRow>,
) {
    if effect == Effect::SoundBars {
        return;
    }
    let parameter = |i: usize, name: &str, bounds| {
        slider_row(
            &format!("p{i}"),
            name,
            i32::from(record.parameters[i]),
            bounds,
        )
    };
    rows.push(colour_row(
        "colour0",
        &tr("Background"),
        shown_colour(record.colours[0]),
    ));
    if effect == Effect::SoundSlider {
        rows.push(parameter(8, &tr("Rotation"), (0, 100)));
    } else if effect == Effect::SoundShift {
        rows.push(parameter(0, &tr("Rotation"), (0, 100)));
        rows.push(parameter(3, &tr("Idle speed"), (0, 100)));
        rows.push(parameter(4, &tr("Activity speed"), (0, 100)));
        rows.push(switch_row(
            "flag1",
            &tr("Reverse direction"),
            record.flag(1),
        ));
    }
    for (i, &slot) in effect.sound_slots().iter().enumerate() {
        let part = i + 1;
        // i18n: one part of a sound effect on an LED strip, numbered from 1
        rows.push(heading_row(&trf("Effect {0}", &[&part])));
        if let Some(row) = picker(slot) {
            rows.push(row);
        }
        rows.push(colour_row(
            &format!("colour{part}"),
            &tr("Colour"),
            shown_colour(record.colours[part]),
        ));
        if effect == Effect::SoundSlider {
            let directions = [
                tr("Outwards from the centre"),
                tr("Inwards to the centre (A)"),
                tr("Inwards to the centre (B)"),
                tr("From the left"),
                tr("From the right"),
                tr("All LEDs"),
            ];
            rows.push(picker_row(
                &format!("p{}", part - 1),
                &tr("Direction"),
                &directions.each_ref().map(String::as_str),
                record.parameters[part - 1].clamp(0, 5) as usize,
            ));
            rows.push(parameter(part + 3, &tr("Speed"), (1, 10)));
        } else if effect == Effect::SoundShift {
            let bit = 1 << part;
            rows.push(switch_row(
                &format!("flag{bit}"),
                &tr("Random colour"),
                record.flag(bit),
            ));
            rows.push(parameter(part, &tr("Effect length"), (1, 10)));
        }
    }
}

pub(super) fn colours_are_random(record: &LedRecord, effect: Effect) -> bool {
    random_replaces_colours(effect) && record.flag(0x08)
}

pub(super) fn effect_rows(
    record: &LedRecord,
    effect: Effect,
    random: bool,
    rows: &mut Vec<PropRow>,
) {
    for control in controls(effect) {
        match control {
            Fixed(1 | 2, _) | Colours if random => {}
            Slider(parameter, text, low, high) => rows.push(slider_row(
                &format!("p{parameter}"),
                &label(text),
                i32::from(record.parameters[parameter]),
                (low, high),
            )),
            Switch(mask, text) => {
                rows.push(switch_row(
                    &format!("flag{mask}"),
                    &label(text),
                    record.flag(mask),
                ));
            }
            Fixed(index, text) => rows.push(PropRow {
                number: preview::ringed(effect),
                on: matches!(
                    effect,
                    Effect::RotatingRainbow
                        | Effect::SingleColour
                        | Effect::Breathing
                        | Effect::ColourShift
                ),
                ..colour_row(
                    &format!("colour{index}"),
                    &label(text),
                    shown_colour(record.colours[index]),
                )
            }),
            Colours => {
                let Some((list, count)) = record.listed_colours() else {
                    continue;
                };
                for place in 0..count {
                    let index = list.first + place;
                    rows.push(colour_row(
                        &format!("colour{index}"),
                        // i18n: one colour of a list an effect goes through; {0} counts from 1
                        &trf("Colour {0}", &[&(place + 1)]),
                        shown_colour(record.colours[index]),
                    ));
                    if count > 1 {
                        rows.push(button_row(
                            &format!("remove-colour{index}"),
                            // i18n: a button below one colour of a list an effect goes through; {0} counts from 1
                            &trf("Take Colour {0} Away", &[&(place + 1)]),
                        ));
                    }
                }
                if list.first + count < record.colours.len() {
                    rows.push(button_row("add-colour", &tr("Add a Colour")));
                }
            }
            Limits => {
                let Some((limits, count)) = record.limit_count() else {
                    continue;
                };
                let number = |key: &str, label: &str, parameter: usize| {
                    number_row(
                        key,
                        label,
                        f64::from(record.parameters[parameter]),
                        1,
                        0,
                        (-f64::from(CURVE_LIMIT), f64::from(CURVE_LIMIT)),
                    )
                };
                let fixed_ends = matches!(effect, Effect::ColourGradient | Effect::SoundBars);
                if !fixed_ends {
                    rows.push(number(
                        &format!("p{}", limits.minimum),
                        &tr("Lowest value shown"),
                        limits.minimum,
                    ));
                }
                for limit in 0..count {
                    rows.push(number(
                        &format!("p{}", limits.first + limit),
                        // i18n: a limit between two parts of a bar; {0} counts from 1
                        &trf("Limit {0}", &[&(limit + 1)]),
                        limits.first + limit,
                    ));
                }
                if !fixed_ends {
                    rows.push(number(
                        &format!("p{}", limits.maximum),
                        &tr("Highest value shown"),
                        limits.maximum,
                    ));
                }
                for part in 0..=count {
                    let index = limits.first_colour + part;
                    if index >= record.colours.len() {
                        break;
                    }
                    rows.push(colour_row(
                        &format!("colour{index}"),
                        // i18n: the colour of one part of a bar, between two limits; {0} counts from 1
                        &trf("Colour of part {0}", &[&(part + 1)]),
                        shown_colour(record.colours[index]),
                    ));
                }
                if count < limits.most {
                    rows.push(button_row("add-limit", &tr("Add a Limit")));
                }
                if count > 1 {
                    rows.push(button_row("remove-limit", &tr("Take a Limit Away")));
                }
            }
        }
    }
}

pub(super) fn follow_rows(record: &LedRecord, switches: &[BySource], rows: &mut Vec<PropRow>) {
    if i32::from(record.source) == LED_SOURCE_NONE {
        return;
    }
    rows.push(slider_row(
        "rising",
        &tr("Attenuation of rising values"),
        i32::from(record.rising),
        (1, 100),
    ));
    rows.push(slider_row(
        "falling",
        &tr("Attenuation of falling values"),
        i32::from(record.falling),
        (1, 100),
    ));
    let span = (-f64::from(CURVE_LIMIT), f64::from(CURVE_LIMIT));
    for switch in switches {
        let on = record.flag(switch.flag);
        rows.push(switch_row(
            &format!("flag{}", switch.flag),
            switch_label(switch.driven),
            on,
        ));
        if !on {
            continue;
        }
        let (prefix, curve) = match switch.curve {
            SourceCurve::First => ("speed", record.speed),
            SourceCurve::Second => ("brightness", record.brightness),
        };
        for (end, text, value, output) in [
            ("from", tr("From the value"), curve.from, curve.at_from),
            ("to", tr("To the value"), curve.to, curve.at_to),
        ] {
            rows.push(number_row(
                &format!("{prefix}-{end}"),
                &text,
                f64::from(value),
                1,
                0,
                span,
            ));
            let (output, scale, decimals) = if switch.driven.in_percent() {
                (f64::from(output), 1, 0)
            } else {
                (brightness_tenths(output), 10, 1)
            };
            rows.push(number_row(
                &format!("{prefix}-at-{end}"),
                output_label(switch.driven),
                output,
                scale,
                decimals,
                (0.0, 100.0),
            ));
        }
    }
}

/// A switch for each follow bit that is set although the effect has no switch for it.
fn leftover_rows(record: &LedRecord, switches: &[BySource], rows: &mut Vec<PropRow>) {
    if i32::from(record.source) == LED_SOURCE_NONE {
        return;
    }
    for flag in [FLAG_SPEED_BY_SOURCE, FLAG_BRIGHTNESS_BY_SOURCE] {
        if record.flag(flag) && switches.iter().all(|switch| switch.flag != flag) {
            rows.push(switch_row(
                &format!("flag{flag}"),
                // i18n: a switch that shows only while it is on; the effect normally has no such setting
                &tr("Extra control by the data source, unusual for this effect"),
                true,
            ));
        }
    }
}

pub(super) fn effect_edits(
    record: &LedRecord,
    switches: &[BySource],
    key: &str,
    text: &str,
) -> Option<Vec<(LedField, i32)>> {
    let number = || text.trim().parse::<f64>().ok().map(|n| n.round() as i32);
    if let Some(index) = key.strip_prefix("colour") {
        let index = index.parse::<u8>().ok()?;
        let original = *record.colours.get(usize::from(index))?;
        let colour = Colour::parse(text)?;
        if colour == shown_colour(original) {
            return Some(Vec::new());
        }
        let hsv = Hsv::from_rgb(colour.red(), colour.green(), colour.blue());
        return Some(panel::colour_fields(index, hsv).to_vec());
    }
    if let Some(bit) = key.strip_prefix("flag") {
        let bit = bit.parse::<u16>().ok()?;
        let flags = if text == "1" {
            record.flags | bit
        } else {
            record.flags & !bit
        };
        return Some(vec![(LedField::Flags, i32::from(flags))]);
    }
    if key.starts_with("add-") || key.starts_with("remove-") {
        let mut next = record.clone();
        let changed = match key {
            "add-colour" => next.add_colour(),
            "add-limit" => next.add_limit(),
            "remove-limit" => next.remove_limit(),
            _ => next.remove_colour(key.strip_prefix("remove-colour")?.parse().ok()?),
        };
        return changed.then(|| next.fields());
    }
    let field = match key {
        "rising" => LedField::Rising,
        "falling" => LedField::Falling,
        "speed-from" => LedField::SpeedFrom,
        "speed-to" => LedField::SpeedTo,
        "speed-at-from" => LedField::SpeedAtFrom,
        "speed-at-to" => LedField::SpeedAtTo,
        "brightness-from" => LedField::BrightnessFrom,
        "brightness-to" => LedField::BrightnessTo,
        "brightness-at-from" => LedField::BrightnessAtFrom,
        "brightness-at-to" => LedField::BrightnessAtTo,
        _ => LedField::Parameter(key.strip_prefix('p')?.parse().ok()?),
    };
    let (low, high) = field.range();
    let output = match field {
        LedField::SpeedAtFrom | LedField::SpeedAtTo => Some(SourceCurve::First),
        LedField::BrightnessAtFrom | LedField::BrightnessAtTo => Some(SourceCurve::Second),
        _ => None,
    };
    let value = if let Some(curve) = output {
        let switch = switches.iter().find(|switch| switch.curve == curve)?;
        if switch.driven.in_percent() {
            number()?.clamp(low, 100)
        } else {
            brightness_raw(f64::from(number()?) / 10.0)
        }
    } else {
        number()?.clamp(low, high)
    };
    Some(vec![(field, value)])
}

impl Controller {
    pub(super) fn rgbpx_record(&self, controller: LedController) -> Option<LedRecord> {
        self.shown
            .as_ref()
            .map(|settings| settings.led_record(controller))
    }

    fn led_name(&self, controller: LedController) -> String {
        self.names
            .as_ref()
            .map(|names| {
                names
                    .get(NameSlot::LedController(controller))
                    .trim()
                    .to_string()
            })
            .filter(|name| !name.is_empty())
            // i18n: what an LED controller is called while it has no name
            .unwrap_or_else(|| trf("LED controller {0}", &[&controller.number()]))
    }

    fn write_record(&mut self, controller: LedController, record: &LedRecord) {
        let changes: Vec<(Setting, i32)> = record
            .fields()
            .into_iter()
            .map(|(field, value)| (Setting::Led(controller, field), value))
            .collect();
        self.change_settings(&changes);
    }

    pub(super) fn refresh_rgbpx(&mut self) {
        let Some(settings) = self.shown.clone() else {
            return;
        };
        if self
            .rgbpx
            .selected
            .is_some_and(|controller| !settings.led_record(controller).present())
        {
            self.rgbpx.selected = None;
        }
        let mut bars = Vec::new();
        let mut lanes = vec![0; STRIP_COUNT];
        let mut room = vec![false; STRIP_COUNT];
        for strip in 0..STRIP_COUNT {
            for controller in controllers_of(strip) {
                let record = settings.led_record(controller);
                if !record.present() {
                    room[strip] = true;
                    continue;
                }
                let colour = layout::bar_colour(controller);
                bars.push(LedBar {
                    controller: controller.index() as i32,
                    strip: strip as i32,
                    lane: lanes[strip],
                    first: i32::from(record.first_led),
                    count: i32::from(record.led_count),
                    name: self.led_name(controller).into(),
                    effect: record.known_effect().map_or("", effect_name).into(),
                    colour: slint::Color::from_rgb_u8(colour.red(), colour.green(), colour.blue()),
                });
                lanes[strip] += 1;
            }
        }
        sync(&self.rgbpx.bars, bars);
        sync(&self.rgbpx.lanes, lanes);
        sync(&self.rgbpx.room, room);
        if let Some(window) = self.window.upgrade() {
            let octo = window.global::<Octo>();
            octo.set_led_selected(
                self.rgbpx
                    .selected
                    .map_or(-1, |controller| controller.index() as i32),
            );
            octo.set_strip_override_open(self.rgbpx.override_open.map_or(-1, |strip| strip as i32));
        }
        self.refresh_strip_rows();
        self.refresh_led_settings();
        self.refresh_strip_override_settings();
    }

    pub(super) fn refresh_strip_rows(&mut self) {
        let status = self.latest().map(|status| status.strips);
        let rows: Vec<StripRow> = (0..STRIP_COUNT)
            .map(|strip| {
                let shown = status.map(|strips| strips[strip]);
                StripRow {
                    // i18n: one of the two LED strips of a device; {0} is 1 or 2
                    name: trf("Strip {0}", &[&(strip + 1)]).into(),
                    factor: shown
                        .map_or_else(
                            || "- - - x".to_string(),
                            |shown| format!("{:.3} x", f64::from(shown.output_scale) / 1000.0),
                        )
                        .into(),
                    output: shown
                        .map_or_else(
                            || "- - - %".to_string(),
                            |shown| {
                                format!("{:.1} %", f64::from(shown.output_centipercent) / 100.0)
                            },
                        )
                        .into(),
                }
            })
            .collect();
        sync(&self.rgbpx.strip_rows, rows);
    }

    fn source_names(&self) -> Vec<String> {
        let name = |slot: Option<NameSlot>, unnamed: String| {
            slot.zip(self.names.as_ref())
                .map(|(slot, names)| names.get(slot).trim().to_string())
                .filter(|name| !name.is_empty())
                .unwrap_or(unnamed)
        };
        SOURCES
            .map(|raw| match raw {
                0..=3 => name(
                    coldplate_proto::octo::TemperatureSensor::new(raw as usize)
                        .map(NameSlot::TemperatureSensor),
                    trf("Sensor {0}", &[&(raw + 1)]),
                ),
                4 => name(Some(NameSlot::Flow), tr("Flow")),
                5..=20 => name(
                    SoftwareSensor::new(raw as usize - 5).map(NameSlot::SoftwareSensor),
                    trf("Software sensor {0}", &[&(raw - 4)]),
                ),
                _ => {
                    let fan = name(
                        usize::try_from(raw - 21)
                            .ok()
                            .and_then(|index| coldplate_proto::octo::Fan::new(index / 2))
                            .map(NameSlot::Fan),
                        trf("Fan {0}", &[&((raw - 21) / 2 + 1)]),
                    );
                    if (raw - 21) % 2 == 0 {
                        // i18n: a data source of an LED controller: {0} is the name of a fan
                        trf("{0}: speed", &[&fan])
                    } else {
                        // i18n: a data source of an LED controller: {0} is the name of a fan; its power in percent
                        trf("{0}: power", &[&fan])
                    }
                }
            })
            .collect()
    }

    fn led_source_reading(&self, raw: i32) -> (String, Option<f32>) {
        let status = self.latest();
        let number = status.and_then(|status| match raw {
            0..=3 => coldplate_engine::fans::source_reading(status, raw)
                .map(|value| f32::from(value) / 100.0),
            5..=20 => {
                let places = values::places_held(status.software_units[raw as usize - 5]);
                coldplate_engine::fans::source_reading(status, raw)
                    .map(|value| f32::from(value) / 10_f32.powi(i32::from(places)))
            }
            4 => self.flow_reading.map(|flow| f32::from(flow) / 10.0),
            21..=36 => {
                let fan = status.fans[(raw - 21) as usize / 2];
                Some(if (raw - 21) % 2 == 0 {
                    f32::from(fan.rpm)
                } else {
                    f32::from(fan.power_centipercent) / 100.0
                })
            }
            _ => None,
        });
        let text = match (raw, number) {
            (21..=36, Some(number)) if (raw - 21) % 2 == 0 => format!("{number:.0} rpm"),
            (21..=36, Some(number)) => format!("{number:.1} %"),
            (21..=36, None) => super::NO_VALUE.to_string(),
            _ => self.source_value(raw),
        };
        (text, number)
    }

    pub(super) fn refresh_led_source(&self) {
        let Some(record) = self
            .rgbpx
            .selected
            .and_then(|controller| self.rgbpx_record(controller))
        else {
            return;
        };
        let sources = SOURCES
            .zip(self.source_names())
            .map(|(raw, name)| SourceChoice {
                raw,
                name: name.into(),
                value: self.led_source_reading(raw).0.into(),
            })
            .collect();
        sync(&self.rgbpx.sources, sources);
        let (text, number) = self.led_source_reading(i32::from(record.source));
        if let Some(window) = self.window.upgrade() {
            let octo = window.global::<Octo>();
            octo.set_led_source_value(text.into());
            octo.set_led_source_fed(number.is_some());
            octo.set_led_source_now(number.unwrap_or_default());
        }
    }

    fn source_span(&self, raw: i32) -> (i16, i16) {
        let by_unit = |unit: Option<Unit>| match unit {
            Some(Unit::Celsius | Unit::Fahrenheit | Unit::Kelvin) => (20, 70),
            Some(Unit::Percent) => (0, 100),
            Some(Unit::Rpm) => (0, 2500),
            Some(Unit::LitrePerHour | Unit::LitrePerMinute) => (0, 300),
            _ => (0, 1000),
        };
        match raw {
            0..=3 => (20, 70),
            4 => (0, 300),
            5..=20 => by_unit(
                SoftwareSensor::new(raw as usize - 5)
                    .and_then(|sensor| self.host_of(sensor))
                    .map(|(_, host)| host.unit),
            ),
            21..=36 if (raw - 21) % 2 == 0 => (0, 2500),
            21..=36 => (0, 100),
            _ => (0, 1000),
        }
    }

    pub(super) fn refresh_led_settings(&mut self) {
        if let Some(window) = self.window.upgrade() {
            let octo = window.global::<Octo>();
            octo.set_screen_sharing(self.sharing_screen);
            octo.set_screen_area(ModelRc::default());
            octo.set_led_parts_open(false);
        }
        let Some(controller) = self.rgbpx.selected else {
            sync_props(&self.rgbpx.settings, Vec::new());
            self.rgbpx
                .columns
                .show(None, Vec::new(), Vec::new(), Vec::new());
            return;
        };
        let Some(record) = self.rgbpx_record(controller) else {
            return;
        };
        let effect = record.known_effect();
        let sample = effect.filter(|effect| !effect.follows_screen());
        sync(
            &self.rgbpx.preview,
            sample.map_or_else(Vec::new, |effect| preview::colours(effect, &record)),
        );
        if let Some(window) = self.window.upgrade() {
            let octo = window.global::<Octo>();
            octo.set_led_preview_turn(
                sample.map_or(0.0, |effect| preview::turn_ms(effect, &record)),
            );
            octo.set_led_preview_swing(
                sample.map_or(0.0, |effect| preview::swing(effect, &record)),
            );
        }
        let mut head = vec![
            heading_row(&effect.map_or_else(
                || trf("Effect {0}", &[&record.effect]),
                |effect| effect_name(effect).to_string(),
            )),
            PropRow {
                maximum: MAX_NAME_LEN as i32,
                ..text_row(
                    "name",
                    // i18n: the name of an LED controller
                    &tr("Name"),
                    &self.led_name(controller),
                )
            },
        ];
        let places = vec![
            number_row(
                "first",
                &tr("First LED"),
                f64::from(record.first_led) + 1.0,
                1,
                0,
                (1.0, f64::from(STRIP_LEDS)),
            ),
            number_row(
                "count",
                &tr("Number of LEDs"),
                f64::from(record.led_count),
                1,
                0,
                (1.0, f64::from(STRIP_LEDS)),
            ),
        ];
        let Some(effect) = effect else {
            let main = vec![
                head[1].clone(),
                note_row(&tr(
                    "Coldplate does not know this effect. It stays on the device as it is.",
                )),
            ];
            sync_props(&self.rgbpx.settings, head);
            self.rgbpx.columns.show(None, main, Vec::new(), places);
            return;
        };
        let names: Vec<&str> = Effect::ALL
            .iter()
            .map(|effect| effect_name(*effect))
            .collect();
        head.push(picker_row(
            "effect",
            &tr("Effect"),
            &names,
            Effect::ALL
                .iter()
                .position(|known| *known == effect)
                .unwrap_or(0),
        ));
        let random = colours_are_random(&record, effect);
        if let (Some((limits, count)), Some(window)) = (record.limit_count(), self.window.upgrade())
        {
            let octo = window.global::<Octo>();
            octo.set_led_limit_low(i32::from(record.parameters[limits.minimum]));
            octo.set_led_limit_high(i32::from(record.parameters[limits.maximum]));
            octo.set_led_limits_blend(effect == Effect::ColourGradient);
            octo.set_led_limits_most(count >= limits.most);
            octo.set_led_limits_crowded(layout::crowded(
                record.parameters[limits.minimum],
                record.parameters[limits.maximum],
                &record.parameters[limits.first..limits.first + count],
            ));
        }
        let (mut main, mut side) = (Vec::new(), Vec::new());
        let waiting = effect == Effect::ColourSwitch && i32::from(record.source) == LED_SOURCE_NONE;
        if let Some(window) = self.window.upgrade() {
            window
                .global::<Octo>()
                .set_led_parts_open(effect == Effect::ColourSwitch && !waiting);
        }
        if !waiting {
            effect_rows(&record, effect, random, &mut main);
        }
        if i32::from(record.source) != LED_SOURCE_NONE {
            for replaced in by_source(effect)
                .iter()
                .filter(|switch| record.flag(switch.flag))
                .filter_map(|switch| replaced_slider(switch.driven))
            {
                main.retain(|row| row.label != label(replaced));
            }
        }
        if effect.follows_screen() {
            self.screen_rows(controller, &mut side);
        } else if effect == Effect::SoundBars {
            self.sound_rows(controller, &record, effect, &mut side);
        } else if effect.follows_sound() {
            self.sound_rows(controller, &record, effect, &mut main);
        } else {
            self.source_rows(&record, effect, &mut side);
        }
        sync_props(&self.rgbpx.settings, head);
        self.rgbpx.columns.show(Some(effect), main, side, places);
        self.refresh_led_source();
    }

    fn screen_area(&self, controller: LedController) -> ScreenArea {
        self.screen_areas
            .get(controller.index())
            .copied()
            .unwrap_or_default()
    }

    fn screen_rows(&self, controller: LedController, rows: &mut Vec<PropRow>) {
        if !self.can_share_screen {
            rows.push(note_row(&tr(
                "Update and restart the Coldplate service to use screen lighting.",
            )));
            return;
        }
        let area = self.screen_area(controller);
        rows.push(heading_row(&tr("Screen area")));
        let edges = [tr("Top"), tr("Bottom"), tr("Left"), tr("Right")];
        rows.push(picker_row(
            "screen-edge",
            &tr("Edge"),
            &edges.each_ref().map(String::as_str),
            area.edge as usize,
        ));
        let number = |key: &str, label: &str, value: u16, low: u16, high: u16| {
            number_row(
                key,
                label,
                f64::from(value) / 10.,
                10,
                1,
                (f64::from(low) / 10., f64::from(high) / 10.),
            )
        };
        rows.push(number(
            "screen-start",
            &tr("Start (%)"),
            area.start,
            0,
            area.end - 1,
        ));
        rows.push(number(
            "screen-end",
            &tr("End (%)"),
            area.end,
            area.start + 1,
            1000,
        ));
        rows.push(number(
            "screen-depth",
            &tr("Depth (%)"),
            area.depth,
            10,
            500,
        ));
        rows.push(number(
            "screen-brightness",
            &tr("Brightness (%)"),
            area.brightness,
            10,
            1000,
        ));
        rows.push(switch_row(
            "screen-reverse",
            &tr("Reverse direction"),
            area.reverse,
        ));
        if let Some(problem) = &self.screen_problem {
            rows.push(note_row(problem));
        }
        let demo = self
            .window
            .upgrade()
            .is_some_and(|w| w.global::<crate::App>().get_demo());
        let note = if demo {
            tr("The demo shows the selected area without reading your screen.")
        } else {
            tr(
                "Sharing continues after the window closes. The service sends only LED colours to the OCTO, for all AMBIENTpx controllers.",
            )
        };
        rows.push(note_row(&note));
        rows.push(button_row(
            "screen-share",
            &if self.sharing_screen {
                tr("Stop Sharing")
            } else {
                tr("Share Screen")
            },
        ));
        if let Some(window) = self.window.upgrade() {
            let (start, span, depth) = (area.start, area.end - area.start, area.depth);
            let rect = match area.edge {
                Edge::Top => [start, 0, span, depth],
                Edge::Bottom => [start, 1000 - depth, span, depth],
                Edge::Left => [0, start, depth, span],
                Edge::Right => [1000 - depth, start, depth, span],
            };
            window
                .global::<Octo>()
                .set_screen_area(ModelRc::from(Rc::new(VecModel::from(
                    rect.map(i32::from).to_vec(),
                ))));
        }
    }

    fn sound_choices(&self, current: SoundSource) -> Vec<SoundSource> {
        let mut choices = vec![
            SoundSource::None,
            SoundSource::Both,
            SoundSource::Left,
            SoundSource::Right,
        ];
        choices.extend(
            self.play
                .service
                .audio
                .filters
                .iter()
                .map(|filter| SoundSource::Filter(filter.id)),
        );
        if !choices.contains(&current) {
            choices.push(current);
        }
        choices
    }

    fn sound_source(&self, controller: LedController, slot: usize) -> SoundSource {
        if slot > 0 {
            return self
                .sound_extra
                .get(controller.index())
                .and_then(|extra| extra.get(slot - 1))
                .copied()
                .unwrap_or(SoundSource::None);
        }
        self.sound_sources
            .get(controller.index())
            .copied()
            .unwrap_or_default()
    }

    fn sound_rows(
        &self,
        controller: LedController,
        record: &LedRecord,
        effect: Effect,
        rows: &mut Vec<PropRow>,
    ) {
        let picker = |slot: usize| {
            if !self.can_send_sound || (slot != 0 && !self.can_set_inputs) {
                return None;
            }
            let current = self.sound_source(controller, slot);
            let choices = self.sound_choices(current);
            let filters = &self.play.service.audio.filters;
            let names: Vec<String> = choices.iter().map(|choice| choice.name(filters)).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            Some(picker_row(
                &format!("sound-input{slot}"),
                // i18n: what an LED controller of a sound effect follows: both channels, one of them or a filter of the audio analysis
                &trc("sound effect", "Follows"),
                &names,
                choices
                    .iter()
                    .position(|choice| *choice == current)
                    .unwrap_or(0),
            ))
        };
        sound_parts(record, effect, rows, picker);
        if effect == Effect::SoundBars {
            // i18n: a heading on the LED controller of a sound effect
            rows.push(heading_row(&tr("Sound")));
        }
        if !self.can_send_sound || (effect != Effect::SoundBars && !self.can_set_inputs) {
            rows.push(note_row(&tr(
                "Update and restart the Coldplate service to choose all sound inputs.",
            )));
        }
        if !self.can_send_sound {
            return;
        }
        if effect == Effect::SoundBars
            && let Some(row) = picker(0)
        {
            rows.push(row);
        }
        if !self.play.service.audio.enabled {
            rows.push(note_row(&tr(
                "The audio analysis is off, so the device gets no sound.",
            )));
            rows.push(button_row(
                "sound-audio-on",
                &tr("Switch On the Audio Analysis"),
            ));
        } else if effect
            .sound_slots()
            .iter()
            .all(|&slot| self.sound_source(controller, slot) == SoundSource::None)
        {
            rows.push(note_row(&tr(
                "With none chosen, Coldplate sends this controller no sound.",
            )));
        }
        if effect == Effect::SoundBars {
            rows.push(slider_row(
                "rising",
                &tr("Attenuation of rising values"),
                i32::from(record.rising),
                (1, 100),
            ));
            rows.push(slider_row(
                "falling",
                &tr("Attenuation of falling values"),
                i32::from(record.falling),
                (1, 100),
            ));
        }
    }

    fn source_rows(&self, record: &LedRecord, effect: Effect, rows: &mut Vec<PropRow>) {
        let source = i32::from(record.source);
        let name = if source == LED_SOURCE_NONE {
            String::new()
        } else {
            usize::try_from(source)
                .ok()
                .and_then(|place| self.source_names().into_iter().nth(place))
                .unwrap_or_else(|| trf("Source {0}", &[&source]))
        };
        rows.push(PropRow {
            kind: layout::SOURCE,
            number: source,
            ..text_row("source", &tr("Data source"), &name)
        });
        let switches = by_source(effect);
        follow_rows(record, &switches, rows);
        leftover_rows(record, &switches, rows);
    }

    pub(super) fn select_led(&mut self, controller: i32) {
        self.rgbpx.selected = usize::try_from(controller)
            .ok()
            .and_then(LedController::new);
        self.refresh_rgbpx();
    }

    fn free_record(&self, strip: usize) -> Option<LedController> {
        controllers_of(strip).find(|controller| {
            self.rgbpx_record(*controller)
                .is_some_and(|record| !record.present())
        })
    }

    pub(super) fn add_led(&mut self, strip: i32) {
        let Some(strip) = usize::try_from(strip)
            .ok()
            .filter(|strip| *strip < STRIP_COUNT)
        else {
            return;
        };
        let Some(controller) = self.free_record(strip) else {
            self.problem(&tr("A strip has room for six controllers."));
            return;
        };
        let record = Effect::RotatingRainbow.defaults(strip as u8, 0, 15);
        self.rgbpx.selected = Some(controller);
        self.write_record(controller, &record);
        self.refresh_rgbpx();
    }

    pub(super) fn remove_led(&mut self, controller: i32) {
        let Some(controller) = usize::try_from(controller)
            .ok()
            .and_then(LedController::new)
        else {
            return;
        };
        if self.rgbpx.selected == Some(controller) {
            self.rgbpx.selected = None;
        }
        self.rgbpx.span_before_effect = None;
        self.write_record(controller, &LedRecord::removed(strip_of(controller) as u8));
        self.refresh_rgbpx();
    }

    pub(super) fn duplicate_led(&mut self, controller: i32) {
        let Some(controller) = usize::try_from(controller)
            .ok()
            .and_then(LedController::new)
        else {
            return;
        };
        let Some(record) = self.rgbpx_record(controller) else {
            return;
        };
        let Some(copy) = self.free_record(strip_of(controller)) else {
            self.problem(&tr("A strip has room for six controllers."));
            return;
        };
        let name = self
            .names
            .as_ref()
            .map(|names| names.get(NameSlot::LedController(controller)));
        self.write_record(copy, &record);
        if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
            self.set_name(&NameSlot::LedController(copy).to_string(), &name);
        }
        self.rgbpx.selected = Some(copy);
        self.refresh_rgbpx();
    }

    pub(super) fn move_led(&mut self, controller: i32, first: i32) {
        let Some(controller) = usize::try_from(controller)
            .ok()
            .and_then(LedController::new)
        else {
            return;
        };
        let Some(record) = self.rgbpx_record(controller) else {
            return;
        };
        let first = first.clamp(0, STRIP_LEDS - i32::from(record.led_count));
        self.rgbpx.selected = Some(controller);
        self.change_settings(&[(Setting::Led(controller, LedField::FirstLed), first)]);
        self.refresh_rgbpx();
    }

    pub(super) fn resize_led(&mut self, controller: i32, first: i32, count: i32) {
        let Some(controller) = usize::try_from(controller)
            .ok()
            .and_then(LedController::new)
        else {
            return;
        };
        let Some(record) = self.rgbpx_record(controller) else {
            return;
        };
        let first = first.clamp(0, STRIP_LEDS - 1);
        let count = count.clamp(1, STRIP_LEDS - first);
        let mut changes = Vec::new();
        if first != i32::from(record.first_led) {
            changes.push((Setting::Led(controller, LedField::FirstLed), first));
        }
        if count != i32::from(record.led_count) {
            changes.push((Setting::Led(controller, LedField::LedCount), count));
        }
        self.rgbpx.selected = Some(controller);
        if !changes.is_empty() {
            self.change_settings(&changes);
        }
        self.refresh_rgbpx();
    }

    pub(super) fn set_led_setting(&mut self, key: &str, text: &str) {
        if key == "screen-stop" || key == "screen-share" {
            self.send(
                Request::ShareScreen {
                    on: key == "screen-share" && !self.sharing_screen,
                },
                Awaiting::Lighting,
            );
            return;
        }
        let Some(controller) = self.rgbpx.selected else {
            return;
        };
        let Some(mut record) = self.rgbpx_record(controller) else {
            return;
        };
        if let Some(key) = key.strip_prefix("panel-") {
            return self.set_panel_colour(controller, key, text);
        }
        let number = text.trim().parse::<f64>().ok();
        let whole = number.map(|number| number.round() as i32);
        let led = |field: LedField| Setting::Led(controller, field);
        match key {
            "name" => {
                self.set_name(&NameSlot::LedController(controller).to_string(), text);
                return;
            }
            "effect" => {
                let Some(effect) = whole
                    .and_then(|place| usize::try_from(place).ok())
                    .and_then(|place| Effect::ALL.get(place).copied())
                else {
                    return;
                };
                if effect.follows_screen() && !self.can_share_screen {
                    self.problem(&tr(
                        "Update and restart the Coldplate service to use screen lighting.",
                    ));
                    self.refresh_led_settings();
                    return;
                }
                if effect.follows_sound() && !self.can_send_sound {
                    self.problem(&tr(
                        "This service cannot send sound to the device. Update and restart the \
                         Coldplate service.",
                    ));
                    self.refresh_led_settings();
                    return;
                }
                if record.known_effect() != Some(effect) {
                    if i32::from(record.source) != LED_SOURCE_NONE {
                        let span = self.source_span(i32::from(record.source));
                        self.rgbpx.span_before_effect = Some((controller, span));
                    }
                    let fresh = effect.defaults(record.strip, record.first_led, record.led_count);
                    self.write_record(controller, &fresh);
                }
            }
            "first" => {
                let Some(first) = whole else { return };
                let first = (first - 1).clamp(0, STRIP_LEDS - i32::from(record.led_count));
                self.change_settings(&[(led(LedField::FirstLed), first)]);
            }
            "count" => {
                let Some(count) = whole else { return };
                let count = count.clamp(1, STRIP_LEDS - i32::from(record.first_led));
                self.change_settings(&[(led(LedField::LedCount), count)]);
            }
            key if key.starts_with("screen-") => {
                let mut area = self.screen_area(controller);
                let Ok(value) = text.parse::<u16>() else {
                    return;
                };
                match key {
                    "screen-edge" => {
                        let Some(edge) = Edge::ALL.get(usize::from(value)) else {
                            return;
                        };
                        area.edge = *edge;
                    }
                    "screen-start" => area.start = value,
                    "screen-end" => area.end = value,
                    "screen-depth" => area.depth = value,
                    "screen-brightness" => area.brightness = value,
                    "screen-reverse" => area.reverse = value != 0,
                    _ => return,
                }
                if area.valid() && self.screen_area(controller) != area {
                    self.send(
                        Request::SetScreenArea {
                            led: controller.number() as u8,
                            area,
                        },
                        Awaiting::Lighting,
                    );
                }
                return;
            }
            key if key.starts_with("sound-input") => {
                let Some(slot) = key
                    .strip_prefix("sound-input")
                    .and_then(|s| s.parse::<usize>().ok())
                else {
                    return;
                };
                if !record
                    .known_effect()
                    .is_some_and(|effect| effect.sound_slots().contains(&slot))
                    || (slot != 0 && !self.can_set_inputs)
                {
                    return;
                }
                let current = self.sound_source(controller, slot);
                let Some(source) = whole
                    .and_then(|place| usize::try_from(place).ok())
                    .and_then(|place| self.sound_choices(current).get(place).copied())
                else {
                    return;
                };
                if source != current {
                    let led = controller.number() as u8;
                    let request = if slot == 0 {
                        Request::SetSoundSource { led, source }
                    } else {
                        Request::SetSoundInput {
                            led,
                            slot: slot as u8,
                            source,
                        }
                    };
                    self.send(request, Awaiting::Lighting);
                }
                return;
            }
            "sound-audio-on" => {
                self.play.service.audio.enabled = true;
                self.send_service();
                self.refresh_audio_settings();
                self.refresh_led_settings();
                return;
            }
            "unfold" => {
                self.rgbpx.columns.unfold();
                self.refresh_led_settings();
                return;
            }
            "source" => {
                let Some(raw) =
                    whole.filter(|raw| *raw == LED_SOURCE_NONE || SOURCES.contains(raw))
                else {
                    return;
                };
                if raw == i32::from(record.source) {
                    return;
                }
                let before = self
                    .rgbpx
                    .span_before_effect
                    .take_if(|(led, _)| *led == controller)
                    .map(|(_, span)| span);
                choose_source(&mut record, raw, before, |source| self.source_span(source));
                self.write_record(controller, &record);
            }
            _ => {
                let switches = record.known_effect().map_or_else(Vec::new, by_source);
                if let Some(changes) = effect_edits(&record, &switches, key, text) {
                    let changes: Vec<_> = changes
                        .into_iter()
                        .map(|(field, value)| (led(field), value))
                        .collect();
                    self.change_settings(&changes);
                } else {
                    self.refresh_led_settings();
                    return;
                }
            }
        }
        self.refresh_rgbpx();
    }

    fn strip_override(&self, strip: usize) -> FanOverride {
        self.overrides
            .get(FIRST_STRIP_CHANNEL + strip)
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn open_strip_override(&mut self, strip: i32) {
        self.rgbpx.override_open = usize::try_from(strip)
            .ok()
            .filter(|strip| *strip < STRIP_COUNT);
        self.rgbpx.draft = None;
        self.rgbpx.picking = false;
        self.override_pick = None;
        self.refresh_rgbpx();
    }

    pub(super) fn refresh_strip_override_settings(&mut self) {
        let Some(strip) = self.rgbpx.override_open else {
            sync_props(&self.rgbpx.override_settings, Vec::new());
            return;
        };
        if self.rgbpx.linking {
            let rows = vec![
                note_row(&tr(
                    "Makes an input value from 0 to 2 in the automation, starting at 1, and links \
                     the output scale to it. It can then be set from overview pages and the tray.",
                )),
                switch_row("make-scale", &tr("Output scale"), self.rgbpx.link_scale),
            ];
            sync_props(&self.rgbpx.override_settings, rows);
            return;
        }
        let over = self.drafted_strip_override(strip);
        let mut rows = vec![
            note_row(&tr(
                "The brightness of the strip is multiplied by the output scale while the \
                 service runs. The device forgets it when it loses power.",
            )),
            picker_row(
                "source",
                &tr("Source"),
                &[tr_static("Input"), tr_static("Data source")],
                usize::from(over.linked),
            ),
        ];
        if over.linked {
            rows.push(linked_row(
                "scale-source",
                &tr("Output scale"),
                self.value_path(&over.scale_source),
                &tr("Take the Output Scale Away"),
            ));
        } else {
            rows.push(scale_row(over.output_scale));
        }
        sync_props(&self.rgbpx.override_settings, rows);
    }

    pub(super) fn drafted_strip_override(&self, strip: usize) -> FanOverride {
        match &self.rgbpx.draft {
            Some((drafted, draft)) if *drafted == strip => draft.clone(),
            _ => self.strip_override(strip),
        }
    }

    pub(super) fn set_strip_override_setting(&mut self, key: &str, text: &str) {
        let Some(strip) = self.rgbpx.override_open else {
            return;
        };
        if self.override_picking().is_some() {
            return;
        }
        let mut over = self.drafted_strip_override(strip);
        match key {
            "open" => {
                self.rgbpx.linking = text == "1";
                self.rgbpx.link_scale = true;
                self.rgbpx.draft = None;
                self.refresh_strip_override_settings();
                return;
            }
            "apply" => {
                self.rgbpx.draft = None;
                self.send_strip_override(strip, over);
                return;
            }
            "make-scale" => {
                self.rgbpx.link_scale = text == "1";
                self.refresh_strip_override_settings();
                return;
            }
            "make" => {
                if !self.rgbpx.link_scale {
                    self.problem(&tr("Switch on at least one part to make an input for."));
                    return;
                }
                self.send(
                    Request::LinkStripOverride {
                        strip: strip as u8 + 1,
                    },
                    Awaiting::Linked,
                );
                return;
            }
            "scale-source" if text == "remove" => over.scale_source.clear(),
            "scale-source" => {
                self.override_pick = None;
                self.rgbpx.picking = true;
                if let Some(window) = self.window.upgrade() {
                    window.global::<Octo>().set_picking_override(true);
                }
                return;
            }
            "scale" => {
                if let Ok(thousandths) = text.trim().parse::<f64>() {
                    over.output_scale = thousandths / 1000.0;
                }
            }
            "source" => over.linked = text == "1",
            "reset" => {
                over = FanOverride {
                    linked: over.linked,
                    ..FanOverride::default()
                }
            }
            _ => return,
        }
        self.rgbpx.draft = Some((strip, over));
        self.refresh_strip_override_settings();
    }

    fn send_strip_override(&mut self, strip: usize, over: FanOverride) {
        self.overrides
            .resize(FIRST_STRIP_CHANNEL + STRIP_COUNT, FanOverride::default());
        self.overrides[FIRST_STRIP_CHANNEL + strip] = over.clone();
        self.send(
            Request::SetStripOverride {
                strip: strip as u8 + 1,
                settings: over,
            },
            Awaiting::Other,
        );
        self.refresh_strip_override_settings();
    }

    pub(super) fn pick_strip_scale(&mut self, id: &str) -> bool {
        if !std::mem::take(&mut self.rgbpx.picking) {
            return false;
        }
        if let Some(window) = self.window.upgrade() {
            window.global::<Octo>().set_picking_override(false);
        }
        let Some(strip) = self.rgbpx.override_open else {
            return true;
        };
        if !self.override_can_follow(2, id) {
            return true;
        }
        let mut over = self.drafted_strip_override(strip);
        over.linked = true;
        over.scale_source = id.to_string();
        self.rgbpx.draft = Some((strip, over));
        self.refresh_strip_override_settings();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(source: i32) -> (i16, i16) {
        match source {
            0..=3 => (20, 70),
            4 => (0, 300),
            _ => (0, 1000),
        }
    }

    fn fed(effect: Effect, flags: i32) -> LedRecord {
        let mut record = effect.defaults(0, 0, 15);
        choose_source(&mut record, 2, None, span);
        record.flags |= flags as u16;
        record
    }

    fn rows(record: &LedRecord) -> Vec<PropRow> {
        let switches = by_source(record.known_effect().unwrap());
        let mut rows = Vec::new();
        follow_rows(record, &switches, &mut rows);
        leftover_rows(record, &switches, &mut rows);
        rows
    }

    fn edited(record: &LedRecord, key: &str, text: &str) -> LedRecord {
        let switches = by_source(record.known_effect().unwrap());
        let mut bytes = record.to_bytes();
        for (field, value) in effect_edits(record, &switches, key, text).unwrap() {
            match field {
                LedField::Flags => bytes[4..6].copy_from_slice(&(value as u16).to_be_bytes()),
                LedField::SpeedAtTo => bytes[15] = value as u8,
                LedField::BrightnessAtTo => bytes[21] = value as u8,
                other => panic!("{other}"),
            }
        }
        LedRecord::parse(&bytes).unwrap()
    }

    #[test]
    fn a_source_starts_the_curves_of_a_colour_switch_as_recorded_on_an_octo() {
        let mut record = fed(Effect::ColourSwitch, 0);
        let curves = |record: &LedRecord| record.to_bytes()[6..22].to_vec();
        let temperature = [
            0, 2, 10, 15, 0, 0x14, 0, 0x46, 0, 0xff, 0, 0x14, 0, 0x46, 0, 0xff,
        ];
        assert_eq!(curves(&record), temperature);
        record.speed.to = 55;
        choose_source(&mut record, 1, None, span);
        assert_eq!(record.speed.to, 55);
        choose_source(&mut record, LED_SOURCE_NONE, None, span);
        let none = [
            0xff, 0xff, 10, 15, 0, 0, 3, 0xe8, 0, 0xff, 0, 0, 3, 0xe8, 0, 0xff,
        ];
        assert_eq!(curves(&record), none);
    }

    #[test]
    fn a_source_of_the_same_unit_keeps_the_range_after_a_change_of_effect() {
        for effect in [Effect::ColourSwitch, Effect::BarGraph] {
            for (source, range) in [(0, (0, 100)), (4, (0, 300))] {
                let mut record = effect.defaults(0, 0, 15);
                choose_source(&mut record, source, Some(span(0)), span);
                for curve in [record.speed, record.brightness] {
                    assert_eq!((curve.from, curve.to), range, "{effect:?} {source}");
                }
            }
        }
    }

    #[test]
    fn each_output_is_shown_and_stored_on_the_scale_of_what_it_controls() {
        for (effect, flag, key, full, typed, stored) in [
            (
                Effect::SingleColour,
                0x4000,
                "speed-at-to",
                1000,
                "750",
                0xbf,
            ),
            (
                Effect::SingleColour,
                0x8000,
                "brightness-at-to",
                1000,
                "750",
                0xbf,
            ),
            (Effect::Breathing, 0x4000, "speed-at-to", 100, "75", 75),
            (Effect::Breathing, 0x8000, "brightness-at-to", 100, "75", 75),
            (
                Effect::RotatingRainbow,
                0x8000,
                "brightness-at-to",
                1000,
                "750",
                0xbf,
            ),
            (Effect::Flame, 0x4000, "speed-at-to", 100, "75", 75),
            (
                Effect::ColourSwitch,
                0x4000,
                "speed-at-to",
                1000,
                "750",
                0xbf,
            ),
        ] {
            let record = fed(effect, flag);
            let shown = rows(&record);
            let row = shown.iter().find(|row| row.key == key).unwrap();
            assert_eq!(row.number, full, "{effect:?} {key}");
            let after = edited(&record, key, typed).to_bytes();
            let at = if flag == 0x4000 { 15 } else { 21 };
            assert_eq!(after[at], stored, "{effect:?} {key}");
        }
    }

    #[test]
    fn a_bit_without_a_switch_stays_until_someone_switches_it_off() {
        for effect in [Effect::Flame, Effect::BarGraph, Effect::ColourGradient] {
            let record = fed(effect, 0x8000);
            let after = edited(&record, "flag16384", "1");
            assert_eq!(after.flags, record.flags | 0x4000);
            assert!(
                rows(&after)
                    .iter()
                    .any(|row| row.key == "flag32768" && row.on)
            );
            let after = edited(&after, "flag32768", "0");
            assert_eq!(after.flags, (record.flags | 0x4000) & 0x7fff);
            assert!(rows(&after).iter().all(|row| row.key != "flag32768"));
        }
    }
}
