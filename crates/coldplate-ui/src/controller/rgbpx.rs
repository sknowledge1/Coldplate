use std::rc::Rc;

use coldplate_ipc::i18n::{tr, tr_later, tr_static, trc, trf};
use coldplate_ipc::{FanOverride, Request, SoundSource, Unit};
use coldplate_proto::octo::{
    CURVE_LIMIT, Effect, FIRST_STRIP_CHANNEL, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE, Hsv,
    LED_SOURCE_NONE, LedController, LedField, LedRecord, MAX_NAME_LEN, NameSlot, STRIP_COUNT,
    STRIP_LEDS, Setting, SoftwareSensor, controllers_of, strip_of,
};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::props::{
    button_row, colour_row, heading_row, note_row, number_row, picker_row, refusing, slider_row,
    switch_row, text_row, value_row,
};
use super::{Awaiting, Controller, sync, sync_props};
use crate::pages::palette::Colour;
use crate::{LedBar, Octo, PropRow, StripRow};

#[derive(Default)]
pub(super) struct Rgbpx {
    selected: Option<LedController>,
    override_open: Option<usize>,
    draft: Option<(usize, f64)>,
    pub(super) picking: bool,
    strip_rows: Rc<VecModel<StripRow>>,
    bars: Rc<VecModel<LedBar>>,
    room: Rc<VecModel<bool>>,
    lanes: Rc<VecModel<i32>>,
    settings: Rc<VecModel<PropRow>>,
    override_settings: Rc<VecModel<PropRow>>,
}

impl Rgbpx {
    pub(super) fn attach(&self, octo: &Octo<'_>) {
        octo.set_strip_rows(ModelRc::from(self.strip_rows.clone()));
        octo.set_led_bars(ModelRc::from(self.bars.clone()));
        octo.set_strip_has_room(ModelRc::from(self.room.clone()));
        octo.set_strip_lanes(ModelRc::from(self.lanes.clone()));
        octo.set_led_settings(ModelRc::from(self.settings.clone()));
        octo.set_strip_override_settings(ModelRc::from(self.override_settings.clone()));
    }
}

#[derive(Clone, Copy)]
enum Control {
    Slider(usize, &'static str, i32, i32),
    Switch(i32, &'static str),
    Colour(usize, &'static str),
    Colours,
    Limits,
}

use Control::{Colour as Fixed, Colours, Limits, Slider, Switch};

const SPEED: &str = "Speed";
const SMOOTHNESS: &str = tr_later("Smoothness");
const WIDTH: &str = tr_later("Width");
const REVERSE: &str = tr_later("Reverse direction");
const RANDOM: &str = tr_later("Random colour");
const BACKGROUND: &str = tr_later("Background");
const COLOUR: &str = tr_later("Colour");
const COLOUR_1: &str = tr_later("Colour 1");
const COLOUR_2: &str = tr_later("Colour 2");
const COLOUR_RANGE: &str = tr_later("Colour range");
const ROTATION: &str = tr_later("Rotation");
const START_DELAY: &str = tr_later("Start delay");
const SHORTEST_INTERVAL: &str = tr_later("Shortest interval");
const LONGEST_INTERVAL: &str = tr_later("Longest interval");

fn controls(effect: Effect) -> Vec<Control> {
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
            Slider(1, tr_later("Intensity"), 1, 100),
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
            Slider(0, tr_later("Intensity"), 1, 100),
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
        Effect::SoundFlash | Effect::SoundSlider | Effect::SoundShift | Effect::Ambient => {
            Vec::new()
        }
    }
}

fn label(text: &str) -> String {
    if text == SPEED {
        trc("LED effect", "Speed")
    } else {
        tr(text)
    }
}

fn effect_name(effect: Effect) -> &'static str {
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

fn effect_description(effect: Effect) -> &'static str {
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

fn speed_flag_label(effect: Effect) -> Option<&'static str> {
    match effect {
        Effect::BarGraph | Effect::ColourGradient => {
            Some(tr_static("Control the rotation by the data source"))
        }
        Effect::ColourSwitch => Some(tr_static("Control the brightness by the data source")),
        Effect::SingleColour | Effect::Flame => None,
        effect if effect.follows_sound() || effect.follows_screen() => None,
        _ => Some(tr_static("Control the speed by the data source")),
    }
}

fn has_brightness_flag(effect: Effect) -> bool {
    !(effect == Effect::ColourSwitch || effect.follows_sound() || effect.follows_screen())
}

fn source_raws() -> Vec<i32> {
    std::iter::once(LED_SOURCE_NONE).chain(0..=36).collect()
}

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
                let colour = record
                    .colours
                    .iter()
                    .find(|colour| colour.value >= 64)
                    .copied()
                    .unwrap_or(record.colours[0]);
                let colour = shown_colour(colour);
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
        let name = |slot: Option<NameSlot>| {
            slot.zip(self.names.as_ref())
                .map(|(slot, names)| names.get(slot).trim().to_string())
                .unwrap_or_default()
        };
        source_raws()
            .into_iter()
            .map(|raw| match raw {
                LED_SOURCE_NONE => tr("None"),
                0..=3 => name(
                    coldplate_proto::octo::TemperatureSensor::new(raw as usize)
                        .map(NameSlot::TemperatureSensor),
                ),
                4 => name(Some(NameSlot::Flow)),
                5..=20 => name(SoftwareSensor::new(raw as usize - 5).map(NameSlot::SoftwareSensor)),
                _ => {
                    let fan = name(
                        usize::try_from(raw - 21)
                            .ok()
                            .and_then(|index| coldplate_proto::octo::Fan::new(index / 2))
                            .map(NameSlot::Fan),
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
        let Some(controller) = self.rgbpx.selected else {
            sync_props(&self.rgbpx.settings, Vec::new());
            return;
        };
        let Some(record) = self.rgbpx_record(controller) else {
            return;
        };
        let effect = record.known_effect();
        let mut rows = vec![heading_row(&effect.map_or_else(
            || trf("Effect {0}", &[&record.effect]),
            |effect| effect_name(effect).to_string(),
        ))];
        rows.push(PropRow {
            maximum: MAX_NAME_LEN as i32,
            ..text_row(
                "name",
                // i18n: the name of an LED controller
                &tr("Name"),
                &self.led_name(controller),
            )
        });
        let names: Vec<&str> = Effect::ALL
            .iter()
            .map(|effect| effect_name(*effect))
            .collect();
        if let Some(effect) = effect {
            rows.push(picker_row(
                "effect",
                &tr("Effect"),
                &names,
                Effect::ALL
                    .iter()
                    .position(|known| *known == effect)
                    .unwrap_or(0),
            ));
            rows.push(note_row(effect_description(effect)));
        }
        rows.push(number_row(
            "first",
            &tr("First LED"),
            f64::from(record.first_led) + 1.0,
            1,
            0,
            (1.0, f64::from(STRIP_LEDS)),
        ));
        rows.push(number_row(
            "count",
            &tr("Number of LEDs"),
            f64::from(record.led_count),
            1,
            0,
            (1.0, f64::from(STRIP_LEDS)),
        ));
        let Some(effect) = effect else {
            rows.push(note_row(&tr(
                "Coldplate does not know this effect. It stays on the device as it is.",
            )));
            sync_props(&self.rgbpx.settings, rows);
            return;
        };
        if effect.follows_screen() {
            rows.push(note_row(&tr(
                "This effect follows what the computer's screen shows, which Coldplate cannot \
                 send to the device. It stays on the device as it is.",
            )));
        }
        for control in controls(effect) {
            match control {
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
                Fixed(index, text) => {
                    rows.push(colour_row(
                        &format!("colour{index}"),
                        &label(text),
                        shown_colour(record.colours[index]),
                    ));
                }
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
        if effect.follows_sound() {
            self.sound_rows(controller, &record, effect, &mut rows);
        } else if !effect.follows_screen() {
            self.source_rows(&record, effect, &mut rows);
        }
        sync_props(&self.rgbpx.settings, rows);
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

    fn sound_source(&self, controller: LedController) -> SoundSource {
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
        // i18n: a heading on the LED controller of a sound effect
        rows.push(heading_row(&tr("Sound")));
        if !self.can_send_sound {
            rows.push(note_row(&tr(
                "This service cannot send sound to the device. Update and restart the Coldplate \
                 service.",
            )));
            return;
        }
        let current = self.sound_source(controller);
        let choices = self.sound_choices(current);
        let filters = &self.play.service.audio.filters;
        let names: Vec<String> = choices.iter().map(|choice| choice.name(filters)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        rows.push(picker_row(
            "sound-source",
            // i18n: what an LED controller of a sound effect follows: both channels, one of them or a filter of the audio analysis
            &trc("sound effect", "Follows"),
            &names,
            choices
                .iter()
                .position(|choice| *choice == current)
                .unwrap_or(0),
        ));
        if !self.play.service.audio.enabled {
            rows.push(note_row(&tr(
                "The audio analysis is off, so the device gets no sound.",
            )));
            rows.push(button_row(
                "sound-audio-on",
                &tr("Switch On the Audio Analysis"),
            ));
        } else if current == SoundSource::None {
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
        } else {
            rows.push(note_row(&tr(
                "Coldplate does not know the other settings of this effect yet. They keep the \
                 values the effect starts with.",
            )));
        }
    }

    fn source_rows(&self, record: &LedRecord, effect: Effect, rows: &mut Vec<PropRow>) {
        rows.push(heading_row(&tr("Data Source")));
        let raws = source_raws();
        let names = self.source_names();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let source = i32::from(record.source);
        rows.push(picker_row(
            "source",
            &tr("Data source"),
            &names,
            raws.iter().position(|raw| *raw == source).unwrap_or(0),
        ));
        if source == LED_SOURCE_NONE {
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
        if let Some(label) = speed_flag_label(effect) {
            let on = record.flag(FLAG_SPEED_BY_SOURCE);
            rows.push(switch_row(
                &format!("flag{FLAG_SPEED_BY_SOURCE}"),
                label,
                on,
            ));
            if on && effect != Effect::ColourSwitch {
                rows.push(number_row(
                    "speed-from",
                    &tr("From the value"),
                    f64::from(record.speed.from),
                    1,
                    0,
                    span,
                ));
                rows.push(number_row(
                    "speed-at-from",
                    &tr("Speed there in %"),
                    f64::from(record.speed.at_from),
                    1,
                    0,
                    (0.0, 100.0),
                ));
                rows.push(number_row(
                    "speed-to",
                    &tr("To the value"),
                    f64::from(record.speed.to),
                    1,
                    0,
                    span,
                ));
                rows.push(number_row(
                    "speed-at-to",
                    &tr("Speed there in %"),
                    f64::from(record.speed.at_to),
                    1,
                    0,
                    (0.0, 100.0),
                ));
            }
        }
        let brightness_on = if effect == Effect::ColourSwitch {
            record.flag(FLAG_SPEED_BY_SOURCE)
        } else if has_brightness_flag(effect) {
            let on = record.flag(FLAG_BRIGHTNESS_BY_SOURCE);
            rows.push(switch_row(
                &format!("flag{FLAG_BRIGHTNESS_BY_SOURCE}"),
                &tr("Control the brightness by the data source"),
                on,
            ));
            on
        } else {
            false
        };
        if brightness_on {
            rows.push(number_row(
                "brightness-from",
                &tr("From the value"),
                f64::from(record.brightness.from),
                1,
                0,
                span,
            ));
            rows.push(number_row(
                "brightness-at-from",
                &tr("Brightness there in %"),
                brightness_tenths(record.brightness.at_from),
                10,
                1,
                (0.0, 100.0),
            ));
            rows.push(number_row(
                "brightness-to",
                &tr("To the value"),
                f64::from(record.brightness.to),
                1,
                0,
                span,
            ));
            rows.push(number_row(
                "brightness-at-to",
                &tr("Brightness there in %"),
                brightness_tenths(record.brightness.at_to),
                10,
                1,
                (0.0, 100.0),
            ));
        }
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
        let Some(controller) = self.rgbpx.selected else {
            return;
        };
        let Some(mut record) = self.rgbpx_record(controller) else {
            return;
        };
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
                if effect.follows_screen() {
                    self.problem(&tr(
                        "Coldplate cannot send what the computer's screen shows, so it does not \
                         set this effect up.",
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
            "add-colour" => {
                if record.add_colour() {
                    self.write_record(controller, &record);
                }
            }
            "add-limit" => {
                if record.add_limit() {
                    self.write_record(controller, &record);
                }
            }
            "remove-limit" => {
                if record.remove_limit() {
                    self.write_record(controller, &record);
                }
            }
            "sound-source" => {
                let current = self.sound_source(controller);
                let Some(source) = whole
                    .and_then(|place| usize::try_from(place).ok())
                    .and_then(|place| self.sound_choices(current).get(place).copied())
                else {
                    return;
                };
                if source != current {
                    self.send(
                        Request::SetSoundSource {
                            led: controller.number() as u8,
                            source,
                        },
                        Awaiting::Sound,
                    );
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
            "source" => {
                let Some(raw) = whole
                    .and_then(|place| usize::try_from(place).ok())
                    .and_then(|place| source_raws().get(place).copied())
                else {
                    return;
                };
                if raw == i32::from(record.source) {
                    return;
                }
                let (from, to) = if raw == LED_SOURCE_NONE {
                    record.flags &= !((FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE) as u16);
                    (0, 1000)
                } else {
                    self.source_span(raw)
                };
                record.source = raw as u16;
                record.speed.from = from;
                record.speed.to = to;
                record.brightness.from = from;
                record.brightness.to = to;
                self.write_record(controller, &record);
            }
            "brightness-at-from" | "brightness-at-to" => {
                let Some(tenths) = number else { return };
                let field = if key == "brightness-at-from" {
                    LedField::BrightnessAtFrom
                } else {
                    LedField::BrightnessAtTo
                };
                self.change_settings(&[(led(field), brightness_raw(tenths / 10.0))]);
            }
            _ => {
                if let Some(index) = key
                    .strip_prefix("remove-colour")
                    .and_then(|index| index.parse::<usize>().ok())
                {
                    if record.remove_colour(index) {
                        self.write_record(controller, &record);
                    }
                } else if let Some(index) = key
                    .strip_prefix("colour")
                    .and_then(|index| index.parse::<u8>().ok())
                {
                    let Some(colour) = Colour::parse(text) else {
                        self.refresh_led_settings();
                        return;
                    };
                    let colour = Hsv::from_rgb(colour.red(), colour.green(), colour.blue());
                    self.change_settings(&[
                        (led(LedField::Hue(index)), i32::from(colour.hue)),
                        (
                            led(LedField::Saturation(index)),
                            i32::from(colour.saturation),
                        ),
                        (led(LedField::Value(index)), i32::from(colour.value)),
                    ]);
                } else if let Some(mask) = key
                    .strip_prefix("flag")
                    .and_then(|mask| mask.parse::<i32>().ok())
                {
                    let flags = if text == "1" {
                        i32::from(record.flags) | mask
                    } else {
                        i32::from(record.flags) & !mask
                    };
                    self.change_settings(&[(led(LedField::Flags), flags)]);
                } else if let Some(parameter) = key
                    .strip_prefix('p')
                    .and_then(|index| index.parse::<u8>().ok())
                {
                    let Some(value) = whole else { return };
                    let value = value.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
                    self.change_settings(&[(led(LedField::Parameter(parameter)), value)]);
                } else {
                    let field = match key {
                        "rising" => LedField::Rising,
                        "falling" => LedField::Falling,
                        "speed-from" => LedField::SpeedFrom,
                        "speed-to" => LedField::SpeedTo,
                        "speed-at-from" => LedField::SpeedAtFrom,
                        "speed-at-to" => LedField::SpeedAtTo,
                        "brightness-from" => LedField::BrightnessFrom,
                        "brightness-to" => LedField::BrightnessTo,
                        _ => return,
                    };
                    let Some(value) = whole else { return };
                    let (low, high) = field.range();
                    let high = if matches!(field, LedField::SpeedAtFrom | LedField::SpeedAtTo) {
                        100
                    } else {
                        high
                    };
                    self.change_settings(&[(led(field), value.clamp(low, high))]);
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
        let over = self.strip_override(strip);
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
            let name = if over.scale_source.is_empty() {
                "---".to_string()
            } else {
                self.info(&over.scale_source)
                    .map_or_else(|| over.scale_source.clone(), |info| info.title.clone())
            };
            rows.push(value_row("scale-source", &tr("Output scale"), &name));
            if !over.scale_source.is_empty() {
                rows.push(button_row("scale-clear", &tr("Take the Output Scale Away")));
            }
            rows.push(note_row(&tr(
                "Makes an input value from 0 to 2 in the automation, starting at 1, and links \
                 the output scale to it. It can then be set from overview pages and the tray.",
            )));
            rows.push(button_row("make", &tr("Make an Input Value and Link It")));
        } else {
            let scale = match self.rgbpx.draft {
                Some((drafted, scale)) if drafted == strip => scale,
                _ => over.output_scale,
            };
            rows.push(refusing(number_row(
                "scale",
                &tr("Output scale"),
                scale,
                1000,
                3,
                (0.0, 10.0),
            )));
            rows.push(button_row("apply", &tr("Apply the Override")));
        }
        rows.push(button_row("reset", &tr("Reset the Override")));
        sync_props(&self.rgbpx.override_settings, rows);
    }

    pub(super) fn set_strip_override_setting(&mut self, key: &str, text: &str) {
        let Some(strip) = self.rgbpx.override_open else {
            return;
        };
        let mut over = self.strip_override(strip);
        if key == "scale" {
            if let Ok(thousandths) = text.trim().parse::<f64>() {
                self.rgbpx.draft = Some((strip, thousandths / 1000.0));
            }
            self.refresh_strip_override_settings();
            return;
        }
        let draft = self.rgbpx.draft.take();
        match key {
            "apply" => {
                let Some((_, scale)) = draft.filter(|(drafted, _)| *drafted == strip) else {
                    return;
                };
                over.output_scale = scale;
            }
            "source" => over.linked = text == "1",
            "scale-clear" => over.scale_source.clear(),
            "reset" => over = FanOverride::default(),
            "scale-source" => {
                self.override_pick = None;
                self.rgbpx.picking = true;
                if let Some(window) = self.window.upgrade() {
                    window.global::<Octo>().set_picking_override(true);
                }
                self.refresh_rows();
                return;
            }
            "make" => {
                self.send(
                    Request::LinkStripOverride {
                        strip: strip as u8 + 1,
                    },
                    Awaiting::Other,
                );
                return;
            }
            _ => return,
        }
        self.send_strip_override(strip, over);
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
        self.refresh_rows();
        let Some(strip) = self.rgbpx.override_open else {
            return true;
        };
        if !self.override_can_follow(2, id) {
            return true;
        }
        let mut over = self.strip_override(strip);
        over.linked = true;
        over.scale_source = id.to_string();
        self.send_strip_override(strip, over);
        true
    }
}
