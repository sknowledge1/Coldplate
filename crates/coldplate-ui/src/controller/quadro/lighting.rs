mod slots;

use std::rc::Rc;

use coldplate_ipc::i18n::{tr, trc, trf};
use coldplate_ipc::quadro::{EffectCopy, EffectSlot, SlotChange, check_led, overlaps};
use coldplate_proto::octo::{Hsv, LedRecord, STRIP_LEDS};
use coldplate_proto::quadro::{
    LedColour, LedController, LedField, LedThreshold, Lighting, Setting, Settings, SingleColour,
    Template,
};
use slint::{Color, ComponentHandle, Model, ModelRc, VecModel};

pub(super) use self::slots::slot_changes;
use self::slots::{
    add_target, copy_key, copy_rows, duplicate_key, free_slot, new_colour, remove_key, slot_hurdle,
    slot_keys, with_template,
};
use super::{Controller, Edit};
use crate::controller::props::{
    colour_row, note_row, number_row, picker_row, refusing, slider_row, switch_row, sync_props,
};
use crate::controller::rgbpx::{effect_description, preview, shown_colour};
use crate::pages::palette::Colour;
use crate::{App, DeviceView, EffectChoices, PropRow, QuadroLight};

#[derive(Default)]
pub(super) struct Lights {
    rows: Rc<VecModel<QuadroLight>>,
    controls: Rc<VecModel<PropRow>>,
}

impl Lights {
    pub(super) fn attach(&self, app: &App) {
        app.set_light_index(-1);
        app.set_light_rows(ModelRc::from(self.rows.clone()));
        app.set_light_controls(ModelRc::from(self.controls.clone()));
    }
}

fn label(field: LedField, effect: Option<Lighting>) -> String {
    match field {
        LedField::FirstLed => tr("First LED"),
        LedField::LedCount => tr("Number of LEDs"),
        LedField::Speed => trc("LED effect", "Speed"),
        LedField::Smoothing => tr("Smoothness"),
        LedField::ChangeSpeed => tr("Colour change speed"),
        LedField::Width => tr("Width"),
        LedField::Range => tr("Colour range"),
        LedField::Blink => tr("Blink"),
        LedField::Fade => tr("Fade between colours"),
        LedField::BySource => tr("Brightness follows the source"),
        LedField::Source => tr("Data source"),
        LedField::Threshold(t) => trf("Threshold {0}", &[&t.number()]),
        LedField::Hue(c) | LedField::Saturation(c) | LedField::Value(c) => {
            match (effect, c.index()) {
                (Some(Lighting::Single), _) => tr("Colour"),
                (Some(Lighting::Switch { .. }), 0) => tr("Below the first threshold"),
                (Some(Lighting::Switch { .. }), i) => trf("From threshold {0}", &[&i]),
                (Some(Lighting::Scanner | Lighting::Blinking { .. }), 0) => tr("Background"),
                (Some(Lighting::Scanner | Lighting::Blinking { .. }), i) => {
                    trf("Colour {0}", &[&i])
                }
                _ => trf("Colour {0}", &[&c.number()]),
            }
        }
    }
}

pub(super) fn description(led: LedController, field: LedField, settings: &Settings) -> String {
    let name = label(field, Lighting::of(&settings.led(led)));
    trf("LED controller {0}: {1}", &[&led.number(), &name])
}

pub(super) fn colour(setting: Setting) -> Option<(LedController, LedColour)> {
    match setting {
        Setting::Led(led, LedField::Hue(c) | LedField::Saturation(c) | LedField::Value(c)) => {
            Some((led, c))
        }
        _ => None,
    }
}

pub(super) fn change(from: Hsv, to: Hsv) -> (String, String) {
    let a = shown_colour(from);
    let b = shown_colour(to);
    if a != b {
        return (a.to_string(), b.to_string());
    }
    let exact = |c: Hsv| format!("{a} (HSV {}, {}, {})", c.hue, c.saturation, c.value);
    (exact(from), exact(to))
}

pub(super) fn changed_slot(edit: &Edit) -> Option<LedController> {
    LedController::all().find(|&led| edit.before.led(led).effect != edit.after.led(led).effect)
}

fn can_edit(app: &App, effect: Lighting) -> bool {
    !effect.animated() || app.get_can_edit_quadro_effects()
}

fn can_place(app: &App, settings: &Settings, led: LedController) -> bool {
    Lighting::of(&settings.led(led)).is_some_and(|effect| can_edit(app, effect))
        && check_led(settings, led).is_ok()
}

fn template_names() -> Vec<String> {
    Template::ALL
        .into_iter()
        .map(|template| match template {
            Template::Single => tr("Single colour"),
            Template::Switch => tr("Colour switch"),
            Template::RotatingRainbow => tr("Rotating rainbow"),
            Template::Blinking => tr("Blinking"),
            Template::Scanner => tr("Scanner"),
            Template::ColourSequence => tr("Colour sequence"),
        })
        .collect()
}

fn effect_choices(app: &App, settings: &Settings, led: LedController) -> EffectChoices {
    if !app.get_can_set_quadro_effects() {
        return EffectChoices::default();
    }
    let record = settings.led(led);
    let empty = record == SingleColour::empty_slot();
    let editable = Lighting::of(&record).is_some_and(|effect| can_edit(app, effect))
        && check_led(settings, led).is_ok();
    if !empty && !editable {
        return EffectChoices::default();
    }
    let current = Template::from_code(record.effect);
    let choices = Template::ALL.map(|template| {
        let record = if current == Some(template) {
            record.clone()
        } else {
            with_template(settings, led, template)
                .map_or_else(|_| template.record(), |after| after.led(led))
        };
        record
            .known_effect()
            .map_or_else(Default::default, |effect| {
                (
                    effect_description(effect).into(),
                    preview::colours(effect, &record).as_slice().into(),
                )
            })
    });
    let (descriptions, samples): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
    let names: Vec<_> = template_names().into_iter().map(Into::into).collect();
    EffectChoices {
        key: "effect".into(),
        current: current
            .and_then(|t| Template::ALL.iter().position(|&other| other == t))
            .map_or(-1, |index| index as i32),
        names: names.as_slice().into(),
        descriptions: descriptions.as_slice().into(),
        samples: samples.as_slice().into(),
    }
}

fn effect_name(record: &LedRecord) -> String {
    match record.effect {
        1 => tr("Single colour"),
        0x12 => tr("Colour switch"),
        code => match Lighting::of(record) {
            Some(Lighting::ColourSequence) => tr("Colour sequence"),
            Some(Lighting::Scanner) => tr("Scanner"),
            Some(Lighting::Blinking { .. }) => tr("Blinking"),
            Some(Lighting::RotatingRainbow) => tr("Rotating rainbow"),
            _ if Lighting::foreign(code).is_some() => crate::controller::rgbpx::code_name(code),
            _ => trf("Effect {0}", &[&code]),
        },
    }
}

pub(super) fn kept_line(led: LedController, device: &LedRecord, backup: &LedRecord) -> String {
    let name = |record: &LedRecord| match record.effect {
        0 => tr("Unused"),
        _ => effect_name(record),
    };
    let empty = SingleColour::empty_slot();
    let editable = (device == &empty || Lighting::of(device).is_some())
        && (backup == &empty
            || Template::from_code(backup.effect)
                .and_then(|template| template.placed(backup.first_led, backup.led_count))
                .is_some_and(|placed| {
                    Lighting::of(backup).is_some()
                        && Lighting::of(backup) == Lighting::of(&placed)
                        && backup.flags == placed.flags
                        && backup.speed == placed.speed
                }));
    let (device, backup) = (name(device), name(backup));
    if !editable {
        return if device == backup {
            // i18n: {0} is an LED controller number and {1} the effect shared by both records
            trf(
                "LED controller {0}: {1}. The effect settings differ. Coldplate cannot restore this effect.",
                &[&led.number(), &device],
            )
        } else {
            // i18n: {0} is a controller number, {1} the device effect and {2} the backup effect
            trf(
                "LED controller {0}: {1}, in the backup {2}. Coldplate cannot restore this effect.",
                &[&led.number(), &device, &backup],
            )
        };
    }
    if device == backup {
        // i18n: {0} is an LED controller number, {1} the effect it shows on the QUADRO and in the backup
        trf(
            "LED controller {0}: {1}. The effect settings differ. Change them under RGBpx.",
            &[&led.number(), &device],
        )
    } else {
        // i18n: {0} is an LED controller number, {1} the effect on the QUADRO, {2} the effect in the backup
        trf(
            "LED controller {0}: {1}, in the backup {2}. Change it under RGBpx.",
            &[&led.number(), &device, &backup],
        )
    }
}

fn editor(app: &App, settings: &Settings, led: LedController, record: &LedRecord) -> Vec<PropRow> {
    if !record.present() {
        if *record == SingleColour::empty_slot() {
            let mut rows = vec![note_row(&if app.get_can_set_quadro_effects() {
                tr("Choose an effect, then place it and set its colours.")
            } else {
                tr("Start with one LED, then choose the range and colour.")
            })];
            if !app.get_can_set_quadro_effects() {
                rows.extend(slot_hurdle(app));
                if app.get_can_change_quadro_slot() {
                    rows.push(note_row(&tr(
                        "Update the Coldplate service to add other effects.",
                    )));
                }
            }
            if app.get_can_copy_quadro_effects() && free_slot(settings) == Some(led) {
                rows.push(note_row(&tr(
                    "To copy an effect here, select its controller and choose Duplicate the Controller.",
                )));
            }
            return rows;
        }
        return vec![note_row(&tr(
            "This unused slot holds other settings. Coldplate leaves it unchanged.",
        ))];
    }
    let Some(effect) = Lighting::of(record) else {
        return vec![note_row(&crate::controller::rgbpx::foreign_note())];
    };
    if !can_edit(app, effect) {
        return vec![note_row(&tr(
            "Update the Coldplate service to edit this QUADRO lighting effect.",
        ))];
    }
    let label = |field| label(field, Some(effect));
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
    let first = i32::from(record.first_led) + 1;
    let count = i32::from(record.led_count);
    let (last_first, longest) = if effect.animated() {
        (STRIP_LEDS + 1 - count, STRIP_LEDS + 1 - first)
    } else {
        (STRIP_LEDS, STRIP_LEDS)
    };
    let mut rows = Vec::new();
    let checked = check_led(settings, led).is_ok();
    rows.extend([
        number(LedField::FirstLed, first, 1, last_first),
        number(LedField::LedCount, count, 1, longest),
    ]);
    for &(field, index, min, max) in effect.parameters() {
        rows.push(slider_row(
            &field.to_string(),
            &label(field),
            record.parameters[index].into(),
            (min, max),
        ));
    }
    if let Lighting::Switch {
        flow,
        low,
        high,
        thresholds,
    } = effect
    {
        if !flow {
            let sources: Vec<_> = app.get_quadro_sources().iter().take(4).collect();
            let names: Vec<_> = sources.iter().map(|s| s.name.as_str()).collect();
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
    for c in LedColour::all().take(effect.colours()) {
        rows.push(colour_row(
            &format!("colour{}", c.number()),
            &label(LedField::Hue(c)),
            shown_colour(record.colours[c.index()]),
        ));
    }
    if effect == Lighting::Single {
        if SingleColour::from_record(record).is_some() {
            if app.get_can_change_quadro_slot() && free_slot(settings).is_none() {
                rows.push(note_row(&tr("No empty slot is available for a copy.")));
            }
            rows.extend(slot_hurdle(app));
        } else if checked && app.get_can_set_quadro_effects() {
            rows.push(note_row(&tr(
                "Other settings in this slot prevent duplication.",
            )));
        } else {
            rows.push(note_row(&tr(
                "Other settings in this slot prevent duplication and removal.",
            )));
        }
    }
    if effect != Lighting::Single {
        rows.extend(copy_rows(app, settings, led));
    }
    rows
}

pub(super) fn slot_problem(app: &App, edit: &Edit, led: LedController) -> String {
    if !app.get_can_copy_quadro_effects()
        && EffectCopy::between(&edit.before, &edit.after).is_some()
    {
        tr("Update the Coldplate service to duplicate or remove this effect.")
    } else if !app.get_can_change_quadro_slot() {
        tr("Update the Coldplate service to add, duplicate or remove a single colour.")
    } else {
        trf(
            "Keep LED controller {0} within LEDs 1 to 90.",
            &[&led.number()],
        )
    }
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
        let mut selected = LedController::new(app.get_light_index() as usize);
        if selected.is_some_and(|led| {
            let shown = lights.rows.row_data(led.index());
            !settings.led(led).present() && shown.is_some_and(|row| row.used)
        }) {
            app.set_light_index(-1);
            selected = None;
        }
        if selected.is_none() {
            sync_props(&lights.controls, slot_hurdle(app).into_iter().collect());
        }
        let mut lane = 0;
        for led in LedController::all() {
            let record = settings.led(led);
            let name = self.channel_label(
                &format!("led{}", led.number()),
                &trf("LED controller {0}", &[&led.number()]),
            );
            let lighting = Lighting::of(&record);
            let effect = match record.effect {
                0 if record != SingleColour::empty_slot() => tr("Unused, with stored settings"),
                0 if app.get_can_copy_quadro_effects() => tr("Empty slot"),
                0 if app.get_can_change_quadro_slot() => tr("Available for a single colour"),
                0 => tr("Unused"),
                _ => effect_name(&record),
            };
            let count = lighting.map_or(0, Lighting::colours);
            let colours: Vec<_> = record
                .colours
                .iter()
                .take(count)
                .map(|c| {
                    let (red, green, blue) = c.to_rgb();
                    Color::from_rgb_u8(red, green, blue)
                })
                .collect();
            let bright = record.colours.iter().take(count).find(|c| c.value >= 64);
            let colour = shown_colour(*bright.unwrap_or(&record.colours[0]));
            let keys = slot_keys(app, settings, led);
            let row = QuadroLight {
                name: name.into(),
                effect: effect.into(),
                first: record.first_led.into(),
                count: record.led_count.into(),
                colours: colours.as_slice().into(),
                effects: if selected == Some(led) {
                    effect_choices(app, settings, led)
                } else {
                    EffectChoices::default()
                },
                colour: Color::from_rgb_u8(colour.red(), colour.green(), colour.blue()),
                lane,
                used: record.present(),
                movable: can_place(app, settings, led),
                add: add_target(app, settings, led).map_or(-1, |to| to.index() as i32),
                duplicate: keys.duplicate.into(),
                remove: keys.remove.into(),
            };
            lane += i32::from(row.used);
            if lights.rows.row_count() <= led.index() {
                lights.rows.push(row);
            } else {
                lights.rows.set_row_data(led.index(), row);
            }
            if selected == Some(led) {
                let mut rows = editor(app, settings, led, &record);
                rows.extend(overlaps(settings, [led]).iter().map(|line| note_row(line)));
                sync_props(&lights.controls, rows);
            }
        }
    }

    pub(in crate::controller) fn place_light(
        &mut self,
        session: i32,
        index: i32,
        first: i32,
        count: i32,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if self.quadro.view != Some(DeviceView::Rgbpx)
            || session != self.quadro.query as i32
            || index != app.get_light_index()
            || !app.get_can_edit_setup()
            || !app.get_can_light_quadro()
        {
            return;
        }
        let (Some(edit), Some(led)) = (&mut self.quadro.edit, LedController::new(index as usize))
        else {
            return;
        };
        if !can_place(&app, &edit.after, led) {
            return;
        }
        let mut updated = edit.after.clone();
        if updated
            .set(Setting::Led(led, LedField::FirstLed), first)
            .is_err()
            || updated
                .set(Setting::Led(led, LedField::LedCount), count)
                .is_err()
            || check_led(&updated, led).is_err()
        {
            return;
        }
        edit.after = updated;
        self.write_soon(&app);
    }

    pub(in crate::controller) fn edit_light(&mut self, index: i32, field: &str, text: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let led = LedController::new(index as usize);
        if self.quadro.view != Some(DeviceView::Rgbpx) {
            return;
        }
        if field == "select" {
            if led.is_none() {
                return;
            }
            app.set_light_index(index);
            self.show_lighting(&app);
            return;
        }
        if !app.get_can_edit_setup()
            || !app.get_can_light_quadro()
            || app.get_light_index() != index
        {
            return;
        }
        let whole_strip = match field {
            "strips" => Some(Setting::LedStripsEnabled),
            "brightness" => Some(Setting::LedBrightness),
            _ => None,
        };
        if let Some(setting) = whole_strip {
            if let Ok(value) = text.parse() {
                self.set_setup(&app, setting, value);
            }
            return;
        }
        let Some(led) = led else {
            return;
        };
        if matches!(field, "effect" | "add" | "remove")
            || ["remove-effect-", "copy-", "duplicate-"]
                .iter()
                .any(|kind| field.starts_with(kind))
        {
            // The service takes such a change only by itself.
            self.write_now(&app);
            self.change_slot(&app, led, field, text);
            return;
        }
        let Some(edit) = &mut self.quadro.edit else {
            return;
        };
        let record = edit.after.led(led);
        let lighting = Lighting::of(&record);
        if lighting.is_none_or(|effect| !can_edit(&app, effect)) {
            return;
        }
        if let Some(c) = field
            .strip_prefix("colour")
            .and_then(|s| s.parse().ok())
            .and_then(LedColour::from_number)
        {
            if c.index() >= lighting.map_or(0, Lighting::colours) {
                return;
            }
            let Some(rgb) = Colour::parse(text).filter(|c| c.alpha() == 255) else {
                self.problem(&tr("Choose a colour or enter it as #RRGGBB."));
                self.show_lighting(&app);
                return;
            };
            if rgb == shown_colour(record.colours[c.index()]) {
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
            self.write_soon(&app);
            return;
        }
        let Ok(mut value) = text.parse::<i32>() else {
            return;
        };
        let Ok(setting) = format!("rgbpx.led{}.{field}", led.number()).parse::<Setting>() else {
            return;
        };
        if let Setting::Led(_, LedField::FirstLed) = setting {
            value = value.saturating_sub(1);
        }
        if lighting.is_some_and(Lighting::animated) {
            let (first, count) = match setting {
                Setting::Led(_, LedField::FirstLed) => (value, record.led_count.into()),
                Setting::Led(_, LedField::LedCount) => (record.first_led.into(), value),
                _ => return self.set_setup(&app, setting, value),
            };
            self.place_light(app.get_setup_session(), index, first, count);
        } else {
            self.set_setup(&app, setting, value);
        }
    }

    fn change_slot(&mut self, app: &App, led: LedController, field: &str, text: &str) {
        let Some(edit) = self
            .quadro
            .edit
            .as_mut()
            .filter(|edit| edit.before == edit.after)
        else {
            return;
        };
        if field == "effect" {
            let Some(template) = text
                .parse::<usize>()
                .ok()
                .and_then(|index| Template::ALL.get(index).copied())
            else {
                return;
            };
            if !app.get_can_set_quadro_effects() {
                return;
            }
            match with_template(&edit.before, led, template) {
                Ok(after) => {
                    edit.after = after;
                    self.write_now(app);
                }
                Err(problem) => {
                    self.problem(&problem);
                    self.show_lighting(app);
                }
            }
            return;
        }
        if field.starts_with("remove-effect-") || field.starts_with("copy-") {
            if !app.get_can_copy_quadro_effects() {
                return;
            }
            if field == remove_key(self.quadro.query as i32, led)
                && app.get_can_set_quadro_effects()
            {
                if let Ok(after) = (EffectSlot { led, effect: None }).apply(&edit.before) {
                    edit.after = after;
                    self.write_now(app);
                }
                return;
            }
            let copy = if field == remove_key(self.quadro.query as i32, led) {
                EffectCopy { led, of: None }
            } else {
                let Some(target) = free_slot(&edit.before) else {
                    return;
                };
                if field != copy_key(self.quadro.query as i32, led, target) {
                    return;
                }
                let Ok(copy) = EffectCopy::duplicate(&edit.before, led, target) else {
                    return;
                };
                copy
            };
            if let Ok(after) = copy.apply(&edit.before) {
                edit.after = after;
                app.set_light_index(copy.led.index() as i32);
                self.write_now(app);
            }
            return;
        }
        if app.get_can_change_quadro_slot() {
            let slot = if field.starts_with("duplicate-") {
                let Some(target) = free_slot(&edit.before) else {
                    return;
                };
                if field != duplicate_key(self.quadro.query as i32, led, target) {
                    return;
                }
                let Ok(copy) = SlotChange::duplicate(&edit.before, led, target) else {
                    return;
                };
                copy
            } else {
                SlotChange {
                    led,
                    single: (field == "add").then(|| new_colour(&edit.before)),
                }
            };
            if let Ok(after) = slot.apply(&edit.before) {
                edit.after = after;
                app.set_light_index(slot.led.index() as i32);
                self.write_now(app);
            }
        }
    }
}
