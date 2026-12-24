use std::rc::Rc;

use coldplate_ipc::SettingChange;
use coldplate_ipc::i18n::{tr, trc, trf};
use coldplate_ipc::quadro::{
    EffectCopy, EffectSlot, Placed, SlotChange, SlotRestore, check_led, overlaps,
};
use coldplate_proto::octo::{Hsv, LedRecord, STRIP_LEDS};
use coldplate_proto::quadro::{
    LedColour, LedController, LedField, LedThreshold, Lighting, Setting, Settings, SingleColour,
    Template,
};
use slint::{Color, ComponentHandle, Model, ModelRc, VecModel};

use super::{Controller, Edit};
use crate::controller::props::{
    button_row, colour_row, note_row, number_row, picker_row, refusing, slider_row, switch_row,
    sync_props,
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
        app.set_light_index(0);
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

fn can_place(app: &App, edit: &Edit, led: LedController, restoring: bool) -> bool {
    let Some(effect) = Lighting::of(&edit.after.led(led)) else {
        return false;
    };
    if let Some(pending) = changed_slot(edit) {
        if restoring || edit.before.led(led).present() {
            return false;
        }
        let supported = match effect {
            Lighting::Single => app.get_can_change_quadro_slot(),
            _ => app.get_can_copy_quadro_effects(),
        };
        if pending != led || !supported {
            return false;
        }
    }
    can_edit(app, effect) && check_led(&edit.after, led).is_ok()
}

fn free_slot(settings: &Settings) -> Option<LedController> {
    LedController::all().find(|&led| settings.led(led) == SingleColour::empty_slot())
}

fn duplicate_key(session: i32, from: LedController, to: LedController) -> String {
    format!("duplicate-{session}-{}-{}", from.number(), to.number())
}

fn copy_key(session: i32, from: LedController, to: LedController) -> String {
    format!("copy-{session}-{}-{}", from.number(), to.number())
}

fn remove_key(session: i32, led: LedController) -> String {
    format!("remove-effect-{session}-{}", led.number())
}

pub(super) fn slot_changes(
    app: &App,
    before: &Settings,
    after: &Settings,
    kept: Option<&Settings>,
) -> Option<Vec<SettingChange>> {
    if !app.get_can_change_quadro_slot() {
        return None;
    }
    if let Some(slot) = SlotChange::between(before, after) {
        return Some(slot.changes());
    }
    if let Some(copy) =
        EffectCopy::between(before, after).filter(|_| app.get_can_copy_quadro_effects())
    {
        return Some(copy.changes());
    }
    if !app.get_can_set_quadro_effects() {
        return None;
    }
    EffectSlot::between(before, after)
        .map(EffectSlot::changes)
        .or_else(|| SlotRestore::between(before, after, kept).map(SlotRestore::changes))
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

fn effect_choices(app: &App, edit: &Edit, led: LedController) -> EffectChoices {
    if !app.get_can_set_quadro_effects() || edit.before != edit.after {
        return EffectChoices::default();
    }
    let record = edit.after.led(led);
    let empty = record == SingleColour::empty_slot();
    let editable = Lighting::of(&record).is_some_and(|effect| can_edit(app, effect))
        && check_led(&edit.after, led).is_ok();
    if !empty && !editable {
        return EffectChoices::default();
    }
    let current = Template::from_code(record.effect);
    let choices = Template::ALL.map(|template| {
        let record = if current == Some(template) {
            record.clone()
        } else {
            template.record()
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
        key: if empty { "add-effect" } else { "effect" }.into(),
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

fn copy_rows(app: &App, edit: &Edit, led: LedController) -> Vec<PropRow> {
    if !app.get_can_copy_quadro_effects() {
        return vec![note_row(&tr(
            "Update the Coldplate service to duplicate or remove this effect.",
        ))];
    }
    if edit.before != edit.after {
        return vec![note_row(&tr(
            "Save or discard your edits before duplicating or removing an effect.",
        ))];
    }
    let settings = &edit.before;
    let mut rows = vec![match free_slot(settings) {
        Some(target) if EffectCopy::duplicate(settings, led, target).is_ok() => button_row(
            &copy_key(app.get_setup_session(), led, target),
            &trf("Duplicate to Controller {0}", &[&target.number()]),
        ),
        Some(_) => note_row(&tr(
            "Check the range, thresholds and colours before duplicating this effect.",
        )),
        None => note_row(&tr("No empty slot is available for a copy.")),
    }];
    let removable = if app.get_can_set_quadro_effects() {
        (EffectSlot { led, effect: None }).apply(settings).is_ok()
    } else {
        (EffectCopy { led, of: None }).apply(settings).is_ok()
    };
    if let Some(twin) = settings.twin(led)
        && removable
    {
        rows.push(note_row(&trf(
            "LED controller {0} holds the same effect, so either can be removed.",
            &[&twin.number()],
        )));
    }
    if removable {
        rows.push(button_row(
            &remove_key(app.get_setup_session(), led),
            &tr("Remove Effect"),
        ));
    }
    if !app.get_can_set_quadro_effects() {
        rows.push(note_row(&tr(
            "Update the Coldplate service to choose another effect or remove a unique one.",
        )));
    }
    rows
}

fn new_colour(settings: &Settings) -> SingleColour {
    let first_led = (0..90)
        .find(|&n| {
            LedController::all().all(|index| {
                let r = settings.led(index);
                r.strip != 0 || !r.present() || n < r.first_led || n - r.first_led >= r.led_count
            })
        })
        .unwrap_or(0);
    SingleColour {
        first_led,
        led_count: 1,
        colour: Hsv::from_rgb(32, 185, 209),
    }
}

fn editor(
    app: &App,
    edit: &Edit,
    led: LedController,
    record: &LedRecord,
    restoring: bool,
) -> Vec<PropRow> {
    let settings = &edit.after;
    let pending = changed_slot(edit);
    if let Some(other) = pending {
        if other != led {
            return vec![note_row(&trf(
                "Save or discard the change to LED controller {0} first.",
                &[&other.number()],
            ))];
        }
        if restoring && record.present() {
            return vec![note_row(&tr(
                "Review and save to restore the previous settings of this slot, or discard the change.",
            ))];
        }
        if edit.before.led(led).present() && record.present() {
            return vec![note_row(&tr(
                "Review and save to change the effect, or discard the change to keep the current one.",
            ))];
        }
        if !record.present() {
            let text = if SingleColour::from_record(&edit.before.led(led)).is_some() {
                tr("Review and save to clear this slot, or discard the change to keep the colour.")
            } else {
                tr("Review and save to clear this slot, or discard the change to keep the effect.")
            };
            return vec![note_row(&text)];
        }
    }
    let clean = edit.before == edit.after;
    let slot_action = |key, label: String| {
        if !app.get_can_change_quadro_slot() {
            note_row(&tr(
                "Update the Coldplate service to add, duplicate or remove a single colour.",
            ))
        } else if clean {
            button_row(key, &label)
        } else {
            note_row(&tr(
                "Save or discard your edits before adding, duplicating or removing a single colour.",
            ))
        }
    };
    if !record.present() {
        if *record == SingleColour::empty_slot() {
            let mut rows = if app.get_can_set_quadro_effects() && clean {
                vec![note_row(&tr(
                    "Choose an effect. Place it and check its colours before saving.",
                ))]
            } else {
                let mut rows = vec![
                    note_row(&tr(
                        "Start with one LED. Choose the range and colour before saving.",
                    )),
                    slot_action("add", tr("Add Single Colour")),
                ];
                if clean && app.get_can_change_quadro_slot() {
                    rows.push(note_row(&tr(
                        "Update the Coldplate service to add other effects.",
                    )));
                }
                rows
            };
            if clean && app.get_can_copy_quadro_effects() && free_slot(settings) == Some(led) {
                rows.push(note_row(&trf(
                    "To copy an effect here, select its controller and choose Duplicate to Controller {0}.",
                    &[&led.number()],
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
    let (last_first, longest) =
        if effect.animated() || (pending.is_some() && effect != Lighting::Single) {
            (STRIP_LEDS + 1 - count, STRIP_LEDS + 1 - first)
        } else {
            (STRIP_LEDS, STRIP_LEDS)
        };
    let mut rows = Vec::new();
    let checked = check_led(&edit.after, led).is_ok();
    rows.extend([
        number(LedField::FirstLed, first, 1, last_first),
        number(LedField::LedCount, count, 1, longest),
    ]);
    if pending.is_some() && effect != Lighting::Single {
        rows.push(note_row(&tr(
            "Place the effect now. Change its other settings after saving.",
        )));
        return rows;
    }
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
    if effect == Lighting::Single && pending.is_none() {
        if SingleColour::from_record(record).is_some() {
            if clean && app.get_can_change_quadro_slot() {
                rows.push(match free_slot(settings) {
                    Some(target) => button_row(
                        &duplicate_key(app.get_setup_session(), led, target),
                        &trf("Duplicate to Controller {0}", &[&target.number()]),
                    ),
                    None => note_row(&tr("No empty slot is available for a copy.")),
                });
            }
            rows.push(slot_action("remove", tr("Remove Single Colour")));
        } else if clean && checked && app.get_can_set_quadro_effects() {
            rows.push(note_row(&tr(
                "Other settings in this slot prevent duplication.",
            )));
            rows.push(button_row(
                &remove_key(app.get_setup_session(), led),
                &tr("Remove Effect"),
            ));
        } else {
            rows.push(note_row(&tr(
                "Other settings in this slot prevent duplication and removal.",
            )));
        }
    }
    if effect != Lighting::Single && pending.is_none() {
        rows.extend(copy_rows(app, edit, led));
    }
    rows
}

pub(super) fn slot_summary(edit: &Edit, led: LedController, restoring: bool) -> Vec<String> {
    let adding = edit.after.led(led).present();
    let active = if adding { &edit.after } else { &edit.before };
    let record = active.led(led);
    let first = u16::from(record.first_led) + 1;
    let last = u16::from(record.first_led) + u16::from(record.led_count);
    let old = edit.before.led(led);
    let mut lines = if adding && old.present() {
        vec![
            trf(
                "LED controller {0}: {1} → {2}",
                &[&led.number(), &effect_name(&old), &effect_name(&record)],
            ),
            trf("LEDs {0}–{1}", &[&first, &last]),
        ]
    } else if Lighting::of(&record).is_some_and(|l| l != Lighting::Single) {
        let name = effect_name(&record);
        vec![
            if adding {
                trf("LED controller {0}: Unused → {1}", &[&led.number(), &name])
            } else {
                trf("LED controller {0}: {1} → Unused", &[&led.number(), &name])
            },
            match active.twin(led) {
                Some(twin) if adding => trf(
                    "LEDs {1}–{2}, same effect as LED controller {0}",
                    &[&twin.number(), &first, &last],
                ),
                Some(twin) => trf(
                    "LED controller {0} keeps the same effect. This slot used LEDs {1}–{2}.",
                    &[&twin.number(), &first, &last],
                ),
                None => trf("LEDs {0}–{1}", &[&first, &last]),
            },
        ]
    } else {
        vec![
            if adding {
                trf(
                    "LED controller {0}: Unused → Single colour",
                    &[&led.number()],
                )
            } else {
                trf(
                    "LED controller {0}: Single colour → Unused",
                    &[&led.number()],
                )
            },
            trf(
                "LEDs {0}–{1}, {2}",
                &[&first, &last, &shown_colour(record.colours[0])],
            ),
        ]
    };
    lines.push(trf(
        "Strip {0}, brightness {1} %",
        &[
            &if active.get(Setting::LedStripsEnabled) != 0 {
                tr("on")
            } else {
                tr("off")
            },
            &format!(
                "{:.1}",
                f64::from(active.get(Setting::LedBrightness)) * 100.0 / 255.0
            ),
        ],
    ));
    if let Some(Placed { template, .. }) =
        EffectSlot::between(&edit.before, &edit.after).and_then(|slot| slot.effect)
        && template != Template::Single
        && !restoring
    {
        lines.push(trf(
            "These settings were recorded on QUADRO firmware {0} only. Writing them on other firmware is untested.",
            &[&template.recorded_on()],
        ));
    }
    lines.extend(overlaps(active, [led]));
    lines
}

impl Controller {
    pub(super) fn kept_quadro(&self) -> Option<&Settings> {
        let target = self.quadro.target.as_ref()?;
        let current = &self.quadro.edit.as_ref()?.before;
        self.quadro
            .undo
            .get(target)
            .filter(|edit| edit.after == *current)
            .map(|edit| &edit.before)
    }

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
        app.set_changing_quadro_slot(changed_slot(edit).is_some());
        let restoring = changed_slot(edit).is_some() && self.kept_quadro() == Some(&edit.after);
        let lights = &self.quadro.lights;
        for led in LedController::all() {
            let record = settings.led(led);
            let name = self.channel_label(
                &format!("led{}", led.number()),
                &trf("LED controller {0}", &[&led.number()]),
            );
            let lighting = Lighting::of(&record);
            let effect = match record.effect {
                0 if record != SingleColour::empty_slot() => tr("Unused, with stored settings"),
                0 if app.get_can_copy_quadro_effects() && edit.before == edit.after => {
                    tr("Empty slot")
                }
                0 if app.get_can_change_quadro_slot() && edit.before == edit.after => {
                    tr("Available for a single colour")
                }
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
                effects: if led.index() == app.get_light_index() as usize {
                    effect_choices(app, edit, led)
                } else {
                    EffectChoices::default()
                },
            };
            if lights.rows.row_count() <= led.index() {
                lights.rows.push(row);
            } else {
                lights.rows.set_row_data(led.index(), row);
            }
            if led.index() == app.get_light_index() as usize {
                let movable = can_place(app, edit, led, restoring);
                app.set_quadro_led_capacity(if movable { STRIP_LEDS } else { 0 });
                let mut rows = editor(app, edit, led, &record, restoring);
                if changed_slot(edit).is_none() || movable {
                    rows.extend(overlaps(settings, [led]).iter().map(|line| note_row(line)));
                }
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
            || app.get_saving_setup()
        {
            return;
        }
        let restoring = self.quadro.edit.as_ref().is_some_and(|edit| {
            changed_slot(edit).is_some() && self.kept_quadro() == Some(&edit.after)
        });
        let (Some(edit), Some(led)) = (&mut self.quadro.edit, LedController::new(index as usize))
        else {
            return;
        };
        if !can_place(&app, edit, led, restoring) {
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
        self.show_setup(&app);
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
        if !app.get_can_edit_setup()
            || !app.get_can_light_quadro()
            || app.get_light_index() != index
        {
            return;
        }
        let restoring = self.quadro.edit.as_ref().is_some_and(|edit| {
            changed_slot(edit).is_some() && self.kept_quadro() == Some(&edit.after)
        });
        let Some(edit) = &mut self.quadro.edit else {
            return;
        };
        if matches!(field, "effect" | "add-effect") {
            let Some(template) = text
                .parse::<usize>()
                .ok()
                .and_then(|index| Template::ALL.get(index).copied())
            else {
                return;
            };
            if !app.get_can_set_quadro_effects() || edit.before != edit.after {
                return;
            }
            let before = &edit.before;
            let after = match (field, template) {
                ("effect", _) => EffectSlot::replaced(before, led, template).apply(before),
                (_, Template::Single) => SlotChange {
                    led,
                    single: Some(new_colour(before)),
                }
                .apply(before),
                _ => {
                    let first_led = new_colour(before).first_led;
                    let room = u8::try_from(STRIP_LEDS).unwrap_or(u8::MAX) - first_led;
                    EffectSlot {
                        led,
                        effect: Some(Placed {
                            template,
                            first_led,
                            led_count: template.record().led_count.min(room),
                        }),
                    }
                    .apply(before)
                }
            };
            match after {
                Ok(after) => {
                    edit.after = after;
                    self.show_setup(&app);
                }
                Err(problem) => {
                    self.problem(&problem);
                    self.show_lighting(&app);
                }
            }
            return;
        }
        if field.starts_with("remove-effect-") || field.starts_with("copy-") {
            if !app.get_can_copy_quadro_effects() || edit.before != edit.after {
                return;
            }
            if field == remove_key(self.quadro.query as i32, led)
                && app.get_can_set_quadro_effects()
            {
                if let Ok(after) = (EffectSlot { led, effect: None }).apply(&edit.before) {
                    edit.after = after;
                    self.show_setup(&app);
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
                self.show_setup(&app);
            }
            return;
        }
        if matches!(field, "add" | "remove") || field.starts_with("duplicate-") {
            if !app.get_can_change_quadro_slot() || edit.before != edit.after {
                return;
            }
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
                self.show_setup(&app);
            }
            return;
        }
        if let Some(pending) = changed_slot(edit)
            && (led != pending
                || restoring
                || edit.before.led(led).present()
                || matches!(field, "strips" | "brightness")
                || !edit.after.led(led).present()
                || (!matches!(field, "first-led" | "led-count")
                    && Lighting::of(&edit.after.led(led)) != Some(Lighting::Single)))
        {
            return;
        }
        let record = edit.after.led(led);
        let lighting = Lighting::of(&record);
        if !matches!(field, "strips" | "brightness")
            && lighting.is_none_or(|effect| !can_edit(&app, effect))
        {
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
        if lighting.is_some_and(Lighting::animated)
            || (changed_slot(edit).is_some() && lighting != Some(Lighting::Single))
        {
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
}
