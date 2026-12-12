use std::rc::Rc;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::octo::{Hsv, LedRecord};
use coldplate_proto::quadro::{
    LedColour, LedController, LedField, LedThreshold, Lighting, Setting, Settings,
};
use slint::{Color, ComponentHandle, Model, ModelRc, VecModel};

use super::Controller;
use crate::controller::props::{
    colour_row, note_row, number_row, picker_row, refusing, switch_row, sync_props,
};
use crate::controller::rgbpx::shown_colour;
use crate::pages::palette::Colour;
use crate::{App, DeviceView, PropRow, QuadroLight};

#[derive(Default)]
pub(super) struct Lights {
    rows: Rc<VecModel<QuadroLight>>,
    controls: Rc<VecModel<PropRow>>,
}

impl Lights {
    pub(super) fn attach(&self, app: &App) {
        app.set_light_index(0);
        app.set_light_rows(ModelRc::from(self.rows.clone()));
        app.set_light_controls(ModelRc::from(self.controls.clone()));
    }
}

fn label(field: LedField) -> String {
    match field {
        LedField::FirstLed => tr("First LED"),
        LedField::LedCount => tr("Number of LEDs"),
        LedField::Blink => tr("Blink"),
        LedField::Fade => tr("Fade between colours"),
        LedField::BySource => tr("Brightness follows the source"),
        LedField::Source => tr("Data source"),
        LedField::Threshold(t) => trf("Threshold {0}", &[&t.number()]),
        LedField::Hue(c) | LedField::Saturation(c) | LedField::Value(c) => {
            trf("Colour {0}", &[&c.number()])
        }
    }
}

pub(super) fn description(led: LedController, field: LedField) -> String {
    trf("LED controller {0} · {1}", &[&led.number(), &label(field)])
}

pub(super) fn colour(setting: Setting) -> Option<(LedController, LedColour)> {
    match setting {
        Setting::Led(led, LedField::Hue(c) | LedField::Saturation(c) | LedField::Value(c)) => {
            Some((led, c))
        }
        _ => None,
    }
}

pub(super) fn change(from: Hsv, to: Hsv) -> String {
    let a = shown_colour(from);
    let b = shown_colour(to);
    if a != b {
        return format!("{a} → {b}");
    }
    format!(
        "{a} (HSV {}, {}, {}) → {b} (HSV {}, {}, {})",
        from.hue, from.saturation, from.value, to.hue, to.saturation, to.value
    )
}

fn editor(app: &App, settings: &Settings, led: LedController, record: &LedRecord) -> Vec<PropRow> {
    let Some(effect) = Lighting::of(record) else {
        return vec![note_row(&if record.effect == 0 {
            tr(
                "This slot is unused. Coldplate can edit existing single colours and colour switches.",
            )
        } else {
            tr(
                "Coldplate cannot edit this effect, source or range yet. Its settings will stay as they are.",
            )
        })];
    };
    let number = |field: LedField, value: i32, min: i32, max: i32| {
        refusing(number_row(
            &field.to_string(),
            &label(field),
            value.into(),
            1,
            0,
            (min.into(), max.into()),
        ))
    };
    let mut rows = vec![
        number(LedField::FirstLed, i32::from(record.first_led) + 1, 1, 90),
        number(LedField::LedCount, record.led_count.into(), 1, 90),
    ];
    if let Lighting::Switch {
        flow,
        low,
        high,
        thresholds,
    } = effect
    {
        if !flow {
            let sources: Vec<_> = app.get_setup_sources().iter().take(4).collect();
            let names: Vec<_> = sources.iter().map(|s| s.as_str()).collect();
            rows.push(picker_row(
                "source",
                &label(LedField::Source),
                &names,
                record.source.into(),
            ));
        }
        rows.push(note_row(&if flow {
            trf(
                "Flow thresholds from {0} to {1} l/h, lowest first.",
                &[&low, &high],
            )
        } else {
            trf(
                "Temperature thresholds from {0} to {1} °C, lowest first.",
                &[&low, &high],
            )
        }));
        for t in LedThreshold::all().take(thresholds) {
            rows.push(number(
                LedField::Threshold(t),
                record.parameters[2 + t.index()].into(),
                low.into(),
                high.into(),
            ));
        }
        for field in [LedField::Fade, LedField::Blink, LedField::BySource] {
            rows.push(switch_row(
                &field.to_string(),
                &label(field),
                settings.get(Setting::Led(led, field)) != 0,
            ));
        }
    }
    for (i, &colour) in record
        .colours
        .iter()
        .take(effect.thresholds() + 1)
        .enumerate()
    {
        let name = if effect == Lighting::Single {
            tr("Colour")
        } else if i == 0 {
            tr("Below the first threshold")
        } else {
            trf("From threshold {0}", &[&i])
        };
        rows.push(colour_row(
            &format!("colour{}", i + 1),
            &name,
            shown_colour(colour),
        ));
    }
    rows
}

impl Controller {
    pub(super) fn show_lighting(&self, app: &App) {
        if self.quadro.view != Some(DeviceView::Rgbpx) {
            return;
        }
        let Some(edit) = &self.quadro.edit else {
            return;
        };
        let settings = &edit.after;
        app.set_strip_name(self.channel_label("strip", &tr("RGBpx strip")).into());
        app.set_strip_on(settings.get(Setting::LedStripsEnabled) == 1);
        app.set_strip_brightness(settings.get(Setting::LedBrightness));
        let lights = &self.quadro.lights;
        for led in LedController::all() {
            let record = settings.led(led);
            let name = self.channel_label(
                &format!("led{}", led.number()),
                &trf("LED controller {0}", &[&led.number()]),
            );
            let effect = match record.effect {
                0 => tr("Unused"),
                1 => tr("Single colour"),
                0x12 => tr("Colour switch"),
                code => trf("Effect {0}", &[&code]),
            };
            let count = Lighting::of(&record).map_or(0, |l| l.thresholds() + 1);
            let colours: Vec<_> = record
                .colours
                .iter()
                .take(count)
                .map(|c| {
                    let (red, green, blue) = c.to_rgb();
                    Color::from_rgb_u8(red, green, blue)
                })
                .collect();
            let row = QuadroLight {
                name: name.into(),
                effect: effect.into(),
                first: record.first_led.into(),
                count: if record.effect == 0 {
                    0
                } else {
                    record.led_count.into()
                },
                colours: colours.as_slice().into(),
            };
            if lights.rows.row_count() <= led.index() {
                lights.rows.push(row);
            } else {
                lights.rows.set_row_data(led.index(), row);
            }
            if led.index() == app.get_light_index() as usize {
                sync_props(&lights.controls, editor(app, settings, led, &record));
            }
        }
    }

    pub(in crate::controller) fn edit_light(&mut self, index: i32, field: &str, text: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let Some(led) = LedController::new(index as usize) else {
            return;
        };
        if self.quadro.view != Some(DeviceView::Rgbpx) || app.get_saving_setup() {
            return;
        }
        if field == "select" {
            app.set_light_index(index);
            self.show_lighting(&app);
            return;
        }
        if !app.get_can_light_quadro() || app.get_light_index() != index {
            return;
        }
        let Some(edit) = &mut self.quadro.edit else {
            return;
        };
        if let Some(c) = field
            .strip_prefix("colour")
            .and_then(|s| s.parse().ok())
            .and_then(LedColour::from_number)
        {
            let Some(rgb) = Colour::parse(text).filter(|c| c.alpha() == 255) else {
                self.problem(&tr("Choose a colour or enter it as #RRGGBB."));
                self.show_lighting(&app);
                return;
            };
            if rgb == shown_colour(edit.after.led(led).colours[c.index()]) {
                return;
            }
            let mut updated = edit.after.clone();
            let hsv = Hsv::from_rgb(rgb.red(), rgb.green(), rgb.blue());
            for (field, value) in [
                (LedField::Hue(c), i32::from(hsv.hue)),
                (LedField::Saturation(c), hsv.saturation.into()),
                (LedField::Value(c), hsv.value.into()),
            ] {
                if updated.set(Setting::Led(led, field), value).is_err() {
                    return;
                }
            }
            edit.after = updated;
            self.show_setup(&app);
            return;
        }
        let Ok(mut value) = text.parse::<i32>() else {
            return;
        };
        let setting = match field {
            "strips" => Setting::LedStripsEnabled,
            "brightness" => Setting::LedBrightness,
            _ => {
                let Ok(key) = format!("rgbpx.led{}.{field}", led.number()).parse::<Setting>()
                else {
                    return;
                };
                if let Setting::Led(_, LedField::FirstLed) = key {
                    value = value.saturating_sub(1);
                }
                key
            }
        };
        self.set_setup(&app, setting, value);
    }
}
