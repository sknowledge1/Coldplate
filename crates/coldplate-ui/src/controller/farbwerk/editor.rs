use std::rc::Rc;

use coldplate_ipc::farbwerk::{self, Slot, copy_effect, number_of_colours, shows_colour, switches};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::rgbpx::{Control, controls};
use coldplate_proto::farbwerk360::{
    CONTROLLER_LEDS, Controller, EFFECTS, FIRST_LED_LIMIT, LedField, PALETTE_COLOURS, Route,
    STRIP_COUNT, Setting, Settings,
};
use coldplate_proto::octo::{Effect, Hsv, LedRecord};
use slint::{Color, ModelRc, VecModel};

use super::super::props::{
    colour_row, note_row, number_row, picker_row, refusing, slider_row, switch_row, sync_props,
};
use super::super::rgbpx::{
    code_name, effect_changes, effect_description, effect_name, foreign_note, label,
    preview::{self, ringed},
};
use crate::pages::palette::Colour;
use crate::{EffectChoices, FarbwerkPosition, FarbwerkSetup, FarbwerkStrip, PropRow, QuadroLight};

fn name(led: Controller) -> String {
    trf("Controller {0}", &[&led.number()])
}

pub(super) fn routes(settings: &Settings, strip: u8) -> Vec<Route> {
    let mut routes = settings.placements().unwrap_or_default();
    routes.retain(|r| r.strip == strip);
    routes.sort_by_key(|r| (r.first_led, r.controller));
    routes
}

pub(super) fn copies(
    settings: &Settings,
    destination: Controller,
) -> impl Iterator<Item = (Route, Settings)> {
    (0..STRIP_COUNT)
        .flat_map(move |strip| routes(settings, strip as u8))
        .filter(move |r| r.controller != destination)
        .filter_map(move |route| {
            let after = copy_effect(settings, route.controller, destination).ok()?;
            (&after != settings).then_some((route, after))
        })
}

pub(super) fn show_sources(
    setup: &mut FarbwerkSetup,
    settings: &Settings,
    destination: Controller,
) {
    let mut sources = vec![tr("Copy effect from…").into()];
    for (route, _) in copies(settings, destination) {
        if let Some(effect) = settings.effect(route.controller) {
            sources.push(
                format!(
                    "{}, RGBpx {} ({})",
                    name(route.controller),
                    route.strip + 1,
                    effect_name(effect)
                )
                .into(),
            );
        }
    }
    setup.copy_sources = sources.as_slice().into();
}

pub(super) fn slots_need_update() -> String {
    tr("Update the Coldplate service to duplicate or remove LED controllers on this farbwerk 360.")
}

pub(super) fn show_slots(
    setup: &mut FarbwerkSetup,
    settings: &Settings,
    led: Controller,
    slots: bool,
    returns: bool,
) {
    setup.slot_controller = led.number() as i32;
    if !slots {
        setup.slot_note = slots_need_update().into();
        return;
    }
    let mut remove = farbwerk::remove(settings, led);
    if remove.is_ok() && !returns && !farbwerk::has_copy(settings, led) {
        remove = Err(tr(
            "Update the Coldplate service to remove an LED controller that no other controller copies.",
        ));
    }
    let duplicate = farbwerk::duplicate(settings, led);
    setup.can_remove = remove.is_ok();
    setup.can_duplicate = duplicate.is_ok();
    let mut notes = Vec::new();
    for reason in [remove.err(), duplicate.err()].into_iter().flatten() {
        if !notes.contains(&reason) {
            notes.push(reason);
        }
    }
    setup.slot_note = notes.join("\n").into();
}

pub(super) fn slot_selection(before: &Settings, after: &Settings) -> Option<Controller> {
    let placed = |settings: &Settings| -> Vec<Controller> {
        settings
            .placements()
            .unwrap_or_default()
            .into_iter()
            .map(|route| route.controller)
            .collect()
    };
    let (old, new) = (placed(before), placed(after));
    new.iter()
        .copied()
        .find(|led| !old.contains(led))
        .or_else(|| new.iter().copied().max())
}

fn palette(
    rows: &mut Vec<PropRow>,
    settings: &Settings,
    led: Controller,
    index: usize,
    text: &str,
) {
    let colour = Setting::Led(led, LedField::Colour(index as u8));
    let intensity = Setting::Led(led, LedField::Intensity(index as u8));
    rows.push(PropRow {
        number: settings.effect(led).map_or(0, ringed),
        ..colour_row(
            &colour.to_string(),
            text,
            Colour::rgb(settings.get(colour).unwrap_or_default() as u32),
        )
    });
    rows.push(slider_row(
        &intensity.to_string(),
        &trf("{0} intensity", &[&text]),
        settings.get(intensity).unwrap_or_default(),
        (0, 255),
    ));
}

fn sample(settings: &Settings, route: Route) -> Option<Vec<Color>> {
    let led = route.controller;
    let effect = settings.effect(led)?;
    let mut record: LedRecord =
        effect.defaults(route.strip, route.first_led, CONTROLLER_LEDS as u8);
    record.flags = settings.get(Setting::Led(led, LedField::Flags))? as u16;
    for (index, parameter) in record.parameters.iter_mut().enumerate() {
        if let Some(value) = settings.get(Setting::Led(led, LedField::Parameter(index as u8))) {
            *parameter = value as i16;
        }
    }
    for (index, colour) in record.colours.iter_mut().enumerate() {
        if shows_colour(settings, led, index as u8) {
            let rgb =
                Colour::rgb(settings.get(Setting::Led(led, LedField::Colour(index as u8)))? as u32);
            *colour = Hsv::from_rgb(rgb.red(), rgb.green(), rgb.blue());
        }
    }
    Some(preview::colours(effect, &record))
}

fn effect_choices(before: &Settings, current: &Settings, route: Route) -> EffectChoices {
    let led = route.controller;
    let samples: Vec<_> = (0..EFFECTS.len())
        .map(|index| {
            edit(before, current, Some(led), "effect", &index.to_string())
                .and_then(|next| sample(&next, route))
                .unwrap_or_default()
                .as_slice()
                .into()
        })
        .collect();
    EffectChoices {
        key: "effect".into(),
        current: EFFECTS
            .iter()
            .position(|&e| current.effect(led) == Some(e))
            .map_or(-1, |index| index as i32),
        names: EFFECTS.map(|e| effect_name(e).into()).as_slice().into(),
        descriptions: EFFECTS
            .map(|e| effect_description(e).into())
            .as_slice()
            .into(),
        samples: samples.as_slice().into(),
    }
}

fn fields(settings: &Settings, route: Route) -> Vec<PropRow> {
    let led = route.controller;
    let Some(effect) = settings.effect(led) else {
        return vec![note_row(&foreign_note())];
    };
    let value = |field| settings.get(Setting::Led(led, field)).unwrap_or_default();
    let count = number_of_colours(settings, led, effect);
    if effect.colour_list().is_some() && count.is_none() {
        return vec![note_row(&tr(
            "Coldplate cannot read the number of colours for this effect. Its settings are read-only.",
        ))];
    }
    let mut rows = vec![
        note_row(effect_description(effect)),
        picker_row(
            "strip",
            &tr("LED output"),
            &["RGBpx 1", "RGBpx 2", "RGBpx 3", "RGBpx 4"],
            usize::from(route.strip),
        ),
        refusing(number_row(
            "first",
            &tr("First LED"),
            f64::from(route.first_led) + 1.0,
            1,
            0,
            (1.0, f64::from(FIRST_LED_LIMIT + 1)),
        )),
        picker_row(
            "effect",
            &tr("Effect"),
            &EFFECTS.map(effect_name),
            EFFECTS
                .iter()
                .position(|&e| e == effect)
                .unwrap_or_default(),
        ),
    ];
    for control in controls(effect) {
        match control {
            Control::Slider(index, text, low, high) => {
                let parameter = LedField::Parameter(index as u8);
                let raw = value(parameter);
                if raw > 100 {
                    rows.push(note_row(&trf(
                        "{0} is outside the known range and will stay unchanged.",
                        &[&label(text)],
                    )));
                } else {
                    rows.push(slider_row(
                        &Setting::Led(led, parameter).to_string(),
                        &label(text),
                        raw,
                        (low.min(raw), high.max(raw)),
                    ));
                }
            }
            Control::Switch(mask, text) => rows.push(switch_row(
                &format!("flag{mask}"),
                &label(text),
                value(LedField::Flags) & mask != 0,
            )),
            Control::Colour(index, text) if effect != Effect::RotatingRainbow => {
                palette(&mut rows, settings, led, index, &label(text))
            }
            Control::Colours => {
                if let (Some(list), Some(count)) = (effect.colour_list(), count) {
                    rows.push(refusing(number_row(
                        "count",
                        &tr("Number of colours"),
                        count as f64,
                        1,
                        0,
                        (1.0, (PALETTE_COLOURS - list.first) as f64),
                    )));
                    for index in 0..count {
                        palette(
                            &mut rows,
                            settings,
                            led,
                            index + list.first,
                            &trf("Colour {0}", &[&(index + 1)]),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    rows
}

pub(super) fn show(
    setup: &mut FarbwerkSetup,
    before: &Settings,
    settings: &Settings,
    selected: &mut Option<Controller>,
    model: &Rc<VecModel<PropRow>>,
) {
    let Some(placements) = settings.placements() else {
        setup.problem =
            tr("Coldplate does not recognise this controller layout. Nothing can be changed here.")
                .into();
        return;
    };
    if selected.is_some_and(|led| !placements.iter().any(|route| route.controller == led)) {
        *selected = None;
    }
    setup.brightness = settings.get(Setting::Brightness).unwrap_or_default();
    let mut strips = Vec::new();
    let mut rows = Vec::new();
    for strip in 0..STRIP_COUNT {
        let mut lights = Vec::new();
        let mut index = -1;
        for route in routes(settings, strip as u8) {
            let led = route.controller;
            let mut light = QuadroLight {
                name: name(led).into(),
                effect: code_name(
                    settings
                        .get(Setting::Led(led, LedField::Effect))
                        .unwrap_or_default(),
                )
                .into(),
                first: route.first_led.into(),
                count: CONTROLLER_LEDS,
                ..Default::default()
            };
            if *selected.get_or_insert(led) == led {
                index = lights.len() as i32;
                rows = fields(settings, route);
                let colours: Vec<_> = rows
                    .iter()
                    .filter(|row| row.kind == 4)
                    .map(|row| row.colour)
                    .collect();
                light.colours = colours.as_slice().into();
                if !setup.locked && rows.iter().any(|row| row.key == "effect") {
                    light.effects = effect_choices(before, settings, route);
                    rows.retain(|row| row.key != "effect");
                }
                setup.current = light.clone();
                if farbwerk::can_move(settings, led) {
                    setup.position = FarbwerkPosition {
                        session: setup.session,
                        controller: led.number() as i32,
                        strip: route.strip.into(),
                        first: route.first_led.into(),
                    };
                    setup.shared = farbwerk::overlaps(settings, [led]).join("\n").into();
                }
            }
            lights.push(light);
        }
        strips.push(FarbwerkStrip {
            lights: lights.as_slice().into(),
            selected: index,
        });
    }
    setup.strips = strips.as_slice().into();
    sync_props(model, rows);
    setup.fields = ModelRc::from(model.clone());
}

fn replace_effect(
    before: &Settings,
    next: &mut Settings,
    led: Controller,
    effect: Effect,
) -> Option<()> {
    let original = before.effect(led)?;
    if next.effect(led)? == effect {
        return Some(());
    }
    for difference in next.differences(before) {
        if let Setting::Led(controller, field) = difference.setting
            && controller == led
            && matches!(
                field,
                LedField::Parameter(_) | LedField::Flags | LedField::Effect
            )
        {
            next.set(difference.setting, difference.to?).ok()?;
        }
    }
    if original == effect {
        return Some(());
    }
    let mut defaults = effect.defaults(0, 0, CONTROLLER_LEDS as u8);
    if effect == Effect::Laser {
        defaults.parameters[3..6].copy_from_slice(&[10, 10, 40]);
    }
    let mask = switches(effect);
    let flags = before.get(Setting::Led(led, LedField::Flags))? & !mask
        | (i32::from(defaults.flags) & mask);
    let mut set = |field, value| next.set(Setting::Led(led, field), value).ok();
    set(LedField::Effect, i32::from(effect.code()))?;
    set(LedField::Flags, flags)?;
    for control in controls(effect) {
        if let Control::Slider(index, ..) = control {
            set(
                LedField::Parameter(index as u8),
                i32::from(defaults.parameters[index]),
            )?;
        }
    }
    if let Some(list) = effect.colour_list() {
        set(
            LedField::Parameter(list.count as u8),
            i32::from(defaults.parameters[list.count]),
        )?;
    }
    match effect {
        Effect::Wave => set(LedField::Parameter(4), 80)?,
        Effect::ColourSequence => set(LedField::Parameter(2), 1)?,
        _ => {}
    }
    Some(())
}

fn keep_hidden_colours(before: &Settings, next: &mut Settings, led: Controller) -> Option<()> {
    for index in 0..PALETTE_COLOURS as u8 {
        if !shows_colour(next, led, index) {
            for field in [LedField::Colour(index), LedField::Intensity(index)] {
                let setting = Setting::Led(led, field);
                if before.get(setting) != next.get(setting) {
                    next.set(setting, before.get(setting)?).ok()?;
                }
            }
        }
    }
    Some(())
}

pub(super) fn edit(
    before: &Settings,
    current: &Settings,
    selected: Option<Controller>,
    key: &str,
    text: &str,
) -> Option<Settings> {
    let mut next = current.clone();
    let number = || text.trim().parse::<i32>().ok();
    if key == "brightness" {
        next.set(Setting::Brightness, number()?).ok()?;
        return Some(next);
    }
    let led = selected?;
    let effect = current.effect(led)?;
    let (field, value) = match key {
        "effect" => {
            replace_effect(before, &mut next, led, *EFFECTS.get(number()? as usize)?)?;
            keep_hidden_colours(before, &mut next, led)?;
            return Some(next);
        }
        "strip" | "first" => {
            let at = |field| current.get(Setting::Led(led, field));
            let (strip, first) = if key == "strip" {
                (number()?, at(LedField::FirstLed)?)
            } else {
                (at(LedField::Strip)?, number()?.checked_sub(1)?)
            };
            return farbwerk::move_controller(
                current,
                led,
                strip.try_into().ok()?,
                first.try_into().ok()?,
            )
            .ok();
        }
        "count" => {
            let list = effect.colour_list()?;
            let count = number()?;
            if !(1..=PALETTE_COLOURS - list.first).contains(&(count as usize)) {
                return None;
            }
            (LedField::Parameter(list.count as u8), count)
        }
        _ if key.starts_with("flag") => {
            let bit = key.strip_prefix("flag")?.parse::<i32>().ok()?;
            let flags = current.get(Setting::Led(led, LedField::Flags))?;
            (
                LedField::Flags,
                if text == "1" {
                    flags | bit
                } else {
                    flags & !bit
                },
            )
        }
        _ => {
            let Setting::Led(controller, field) = key.parse().ok()? else {
                return None;
            };
            if controller != led {
                return None;
            }
            let value = match field {
                LedField::Colour(_) => (Colour::parse(text)?.0 & 0xffffff) as i32,
                LedField::Parameter(_) | LedField::Intensity(_) => number()?,
                _ => return None,
            };
            (field, value)
        }
    };
    next.set(Setting::Led(led, field), value).ok()?;
    if key == "count" {
        keep_hidden_colours(before, &mut next, led)?;
    }
    Some(next)
}

fn span(route: &Route) -> String {
    let first = i32::from(route.first_led);
    trf(
        "RGBpx {0}, LEDs {1}–{2}",
        &[&(route.strip + 1), &(first + 1), &(first + CONTROLLER_LEDS)],
    )
}

pub(super) fn slot_summary(before: &Settings, after: &Settings, slot: Slot) -> String {
    let old = before.placements().unwrap_or_default();
    let new = after.placements().unwrap_or_default();
    let mut lines = Vec::new();
    for route in old
        .iter()
        .filter(|route| !new.iter().any(|r| r.controller == route.controller))
    {
        lines.push(trf("Remove controller {0}", &[&route.controller.number()]));
        lines.push(span(route));
        lines.push(tr("Restore Previous brings it back until the next change."));
        if matches!(slot, Slot::Remove { .. }) && !farbwerk::has_copy(before, route.controller) {
            lines.push(tr(
                "No other controller holds these settings, and Coldplate cannot create them from defaults. After the next change, only a backup or a copy kept before writing brings it back.",
            ));
        }
        lines.push(tr("Coldplate assumes each controller lights 15 LEDs."));
        lines.extend(farbwerk::overlaps(before, [route.controller]));
    }
    let added: Vec<Route> = new
        .iter()
        .filter(|route| !old.iter().any(|r| r.controller == route.controller))
        .copied()
        .collect();
    for route in &added {
        lines.push(match slot {
            Slot::Duplicate { from } => trf(
                "Duplicate controller {0} as controller {1}",
                &[&from, &route.controller.number()],
            ),
            Slot::Return { .. } => trf(
                "Put back controller {0} from the backup",
                &[&route.controller.number()],
            ),
            _ => trf(
                "Restore controller {0} with its earlier settings",
                &[&route.controller.number()],
            ),
        });
        lines.push(span(route));
    }
    match slot {
        Slot::Duplicate { .. } => lines.push(tr(
            "The copy keeps all settings, including hidden ones. Overlapping effects may change the colours. Apply before moving the copy.",
        )),
        Slot::Return { .. } => lines.push(tr(
            "The controller comes back with every setting the backup holds for it, including hidden ones.",
        )),
        _ => {}
    }
    if !added.is_empty() {
        lines.push(tr("Coldplate assumes each controller lights 15 LEDs."));
        lines.extend(farbwerk::overlaps(
            after,
            added.iter().map(|route| route.controller),
        ));
    }
    lines.join("\n")
}

pub(super) fn summary(before: &Settings, after: &Settings, copied_from: Option<Route>) -> String {
    let mut lines = Vec::new();
    let brightness = |settings: &Settings| {
        format!(
            "{:.1} %",
            f64::from(settings.get(Setting::Brightness).unwrap_or_default()) * 100.0 / 255.0
        )
    };
    if before.get(Setting::Brightness) != after.get(Setting::Brightness) {
        lines.push(trf(
            "{0}  {1} → {2}",
            &[
                &tr("Brightness on all outputs"),
                &brightness(before),
                &brightness(after),
            ],
        ));
    }
    let differences = before.differences(after);
    let old = before.placements().unwrap_or_default();
    let mut changed = Vec::new();
    for route in after.placements().unwrap_or_default() {
        let led = route.controller;
        if !differences
            .iter()
            .any(|change| matches!(change.setting,Setting::Led(c,_) if c==led))
        {
            continue;
        }
        let Some(original) = old.iter().find(|r| r.controller == led) else {
            continue;
        };
        changed.push(led);
        lines.push(match copied_from {
            Some(source) => trf(
                "Copy from controller {0} on RGBpx {1} to controller {2} on RGBpx {3}",
                &[
                    &source.controller.number(),
                    &(source.strip + 1),
                    &led.number(),
                    &(route.strip + 1),
                ],
            ),
            None => name(led),
        });
        let same = before.effect(led) == after.effect(led);
        let details = effect_changes(&fields(before, *original), &fields(after, route), |key| {
            same || matches!(key, "strip" | "first" | "effect")
        });
        if details.is_empty() {
            lines.push(tr("Stored effect settings changed."));
        }
        lines.extend(details);
        if *original != route {
            lines.push(span(&route));
        }
    }
    if !changed.is_empty() {
        lines.push(tr("Coldplate assumes each controller lights 15 LEDs."));
        lines.extend(farbwerk::overlaps(after, changed));
    }
    lines.join("\n")
}
