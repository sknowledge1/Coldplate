use std::rc::Rc;

use coldplate_ipc::highflow::lighting::{
    copy_into, duplicate, free_controller, local, replacement, validate,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::rgbpx::by_source_on_highflow;
use coldplate_proto::highflow::{
    LED_SOURCES, LedController, NameSlot, Names, Setting, Settings, strip_leds,
};
use coldplate_proto::octo::{
    Effect, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE, LED_SOURCE_NONE, LedField, LedRecord,
};
use slint::VecModel;

use super::super::props::{
    button_row, heading_row, note_row, number_row, picker_row, refusing, splice_props,
};
use super::super::rgbpx::{
    colours_are_random, effect_changes, effect_description, effect_edits, effect_name, effect_rows,
    follow_rows, row_value,
};
use crate::{FlowSetup, PropRow, QuadroLight};

#[derive(Default)]
pub(super) struct Editor {
    selected: usize,
    controls: Rc<VecModel<PropRow>>,
}

fn name(led: LedController) -> String {
    trf("Controller {0}", &[&led.number()])
}

fn title(record: &LedRecord) -> String {
    if !record.present() {
        return tr("Unused");
    }
    record.known_effect().map_or_else(
        || trf("Effect {0}", &[&record.effect]),
        |e| effect_name(e).to_string(),
    )
}

fn effects() -> impl Iterator<Item = Option<Effect>> {
    std::iter::once(None).chain(Effect::ALL.into_iter().filter(|e| local(*e)).map(Some))
}

fn source(names: Option<&Names>, raw: i32) -> String {
    match raw {
        LED_SOURCE_NONE => tr("None"),
        28 => tr("Sound"),
        _ => super::names::source(names, raw),
    }
}

fn controls(led: LedController, record: &LedRecord, names: Option<&Names>) -> Vec<PropRow> {
    let random = record
        .known_effect()
        .is_some_and(|effect| colours_are_random(record, effect));
    stored(led, record, names, random)
}

fn stored(
    led: LedController,
    record: &LedRecord,
    names: Option<&Names>,
    random: bool,
) -> Vec<PropRow> {
    let unused = tr("Unused");
    let labels: Vec<_> = effects()
        .map(|effect| match effect {
            Some(e) => effect_name(e),
            None => unused.as_str(),
        })
        .collect();
    let selected = effects()
        .position(|effect| effect == record.known_effect())
        .unwrap_or(0);
    let mut rows = vec![picker_row("effect", &tr("Effect"), &labels, selected)];
    let Some(effect) = record.known_effect() else {
        return rows;
    };
    rows.push(note_row(effect_description(effect)));
    for (key, label, number) in [
        ("first", tr("First LED"), i32::from(record.first_led) + 1),
        ("count", tr("Number of LEDs"), i32::from(record.led_count)),
    ] {
        rows.push(refusing(number_row(
            key,
            &label,
            f64::from(number),
            1,
            0,
            (1.0, f64::from(strip_leds(led))),
        )));
    }
    effect_rows(record, effect, random, &mut rows);
    rows.push(heading_row(&tr("Data Source")));
    let labels: Vec<_> = LED_SOURCES
        .iter()
        .map(|&(code, _)| source(names, code))
        .collect();
    let options: Vec<_> = labels.iter().map(String::as_str).collect();
    let index = LED_SOURCES
        .iter()
        .position(|&(code, _)| code == i32::from(record.source))
        .unwrap_or(0);
    rows.push(picker_row("source", &tr("Data source"), &options, index));
    follow_rows(record, &by_source_on_highflow(effect), &mut rows);
    rows
}

fn controller(names: Option<&Names>, led: LedController) -> String {
    super::names::named(names, NameSlot::LedController(led), &name(led))
}

fn range(led: LedController, record: &LedRecord) -> Option<(i32, i32)> {
    let first = i32::from(record.first_led) + 1;
    let last = i32::from(record.first_led) + i32::from(record.led_count);
    (record.present()
        && Setting::Led(led, LedField::Strip).accepts(i32::from(record.strip))
        && first <= last
        && last <= strip_leds(led))
    .then_some((first, last))
}

fn overlaps(
    settings: &Settings,
    names: Option<&Names>,
    include: impl Fn(LedController) -> bool,
) -> Vec<String> {
    let ranges: Vec<_> = LedController::all()
        .filter_map(|led| {
            let record = settings.led(led);
            let (first, last) = range(led, &record)?;
            Some((led, record.strip, first, last, include(led)))
        })
        .collect();
    let mut notes = Vec::new();
    for (i, &(led, strip, first, last, changed)) in ranges.iter().enumerate() {
        for &(other, which, start, end, touched) in &ranges[i + 1..] {
            if strip != which || !(changed || touched) {
                continue;
            }
            let low = first.max(start);
            let high = last.min(end);
            if low <= high {
                let left = controller(names, led);
                let right = controller(names, other);
                notes.push(if low == high {
                    trf("{0} and {1} share LED {2}.", &[&left, &right, &low])
                } else {
                    trf(
                        "{0} and {1} share LEDs {2}–{3}.",
                        &[&left, &right, &low, &high],
                    )
                });
            }
        }
    }
    notes
}

pub(super) fn summary(before: &Settings, after: &Settings, names: Option<&Names>) -> String {
    let mut lines = Vec::new();
    for (setting, label) in [
        (Setting::LedStripsEnabled, tr("Enable LEDs")),
        (Setting::LedBrightness, tr("Brightness")),
    ] {
        let fmt = |raw| {
            if setting == Setting::LedBrightness {
                format!("{:.1} %", f64::from(raw) * 100.0 / 255.0)
            } else if raw == 1 {
                tr("On")
            } else {
                tr("Off")
            }
        };
        if before.get(setting) != after.get(setting) {
            lines.push(trf(
                "{0}  {1} → {2}",
                &[&label, &fmt(before.get(setting)), &fmt(after.get(setting))],
            ));
        }
    }
    for led in LedController::all() {
        let a = before.led(led);
        let b = after.led(led);
        if a == b {
            continue;
        }
        let old = stored(led, &a, None, false);
        let new = stored(led, &b, None, false);
        let mut details = effect_changes(&old, &new, |key| {
            a.effect == b.effect || matches!(key, "effect" | "first" | "count" | "source")
        });
        if a.effect == b.effect {
            for row in &old {
                if (row.key.starts_with("colour") || row.key.starts_with('p'))
                    && !new.iter().any(|r| r.key == row.key)
                    && let Some(value) = row_value(row)
                {
                    details.push(trf("{0}  {1} → removed", &[&row.label, &value]));
                }
            }
        }
        if details.is_empty() {
            details.push(tr("Stored effect settings changed."));
        }
        lines.push(trf("{0}: {1}", &[&controller(names, led), &title(&b)]));
        lines.extend(details);
    }
    lines.extend(overlaps(after, names, |led| {
        before.led(led) != after.led(led)
    }));
    lines.join("\n")
}

fn duplicate_key(session: i32, from: LedController, to: LedController) -> String {
    format!("duplicate-{session}-{}-{}", from.number(), to.number())
}

fn copies(
    session: i32,
    before: &Settings,
    draft: &Settings,
    destination: LedController,
) -> (String, Vec<(LedController, Settings)>) {
    let mut key = format!("copy-{session}-{}", destination.number());
    let mut choices = Vec::new();
    for source in LedController::all() {
        if let Some(after) = copy_into(before, draft, source, destination) {
            key.push_str(&format!("-{}", source.number()));
            choices.push((source, after));
        }
    }
    (key, choices)
}

fn show_copies(
    setup: &mut FlowSetup,
    before: &Settings,
    draft: &Settings,
    destination: LedController,
    names: Option<&Names>,
) {
    let (key, choices) = copies(setup.session, before, draft, destination);
    if choices.is_empty() {
        return;
    }
    let mut labels = vec![tr("Copy effect from…").into()];
    for (from, _) in choices {
        labels.push(format!("{} ({})", controller(names, from), title(&draft.led(from))).into());
    }
    setup.copy_key = key.into();
    setup.copy_sources = labels.as_slice().into();
}

impl Editor {
    pub(super) fn show(
        &self,
        setup: &mut FlowSetup,
        before: &Settings,
        settings: &Settings,
        names: Option<&Names>,
        editable: bool,
    ) {
        setup.light_index = self.selected as i32;
        setup.leds_on = settings.get(Setting::LedStripsEnabled) != 0;
        setup.brightness = settings.get(Setting::LedBrightness);
        let mut lights = Vec::new();
        for led in LedController::all() {
            let record = settings.led(led);
            let mut colours = Vec::new();
            if self.selected == led.index() {
                let rows = match validate(led, &before.led(led)) {
                    Err(reason) => vec![
                        note_row(&reason),
                        note_row(&trf(
                            "Data source: {0}",
                            &[&source(names, i32::from(record.source))],
                        )),
                    ],
                    Ok(()) => {
                        let mut rows = controls(led, &record, names);
                        if editable && record.present() {
                            if range(led, &record).is_some() {
                                setup.led_capacity = strip_leds(led);
                            }
                            if setup.problem.is_empty() {
                                let action = match free_controller(before, settings, record.strip) {
                                    Ok(target) => button_row(
                                        &duplicate_key(setup.session, led, target),
                                        &trf("Duplicate to Controller {0}", &[&target.number()]),
                                    ),
                                    Err(reason) => note_row(&reason),
                                };
                                rows.insert(0, action);
                                show_copies(setup, before, settings, led, names);
                            }
                        }
                        rows
                    }
                };
                setup.light_overlaps = overlaps(settings, names, |other| led == other)
                    .join("\n")
                    .into();
                colours.extend(
                    rows.iter()
                        .filter(|row| row.kind == 4)
                        .map(|row| row.colour),
                );
                splice_props(&self.controls, rows);
                setup.fields = self.controls.clone().into();
            }
            lights.push(QuadroLight {
                name: controller(names, led).into(),
                effect: title(&record).into(),
                first: record.first_led.into(),
                count: if record.present() {
                    record.led_count.into()
                } else {
                    0
                },
                colours: colours.as_slice().into(),
                ..Default::default()
            });
        }
        setup.lights = lights.as_slice().into();
    }

    pub(super) fn edit(
        &mut self,
        before: &Settings,
        settings: &mut Settings,
        session: i32,
        key: &str,
        raw: &str,
    ) -> Option<()> {
        if key == "select" {
            self.selected = LedController::new(raw.parse().ok()?)?.index();
            return Some(());
        }
        if matches!(key, "brightness" | "strips") {
            let setting = if key == "brightness" {
                Setting::LedBrightness
            } else {
                Setting::LedStripsEnabled
            };
            return settings.set(setting, raw.parse().ok()?).ok();
        }
        let led = LedController::new(self.selected)?;
        if key.starts_with("duplicate-") {
            let (target, after) = duplicate(before, settings, led).ok()?;
            if key != duplicate_key(session, led, target) {
                return None;
            }
            *settings = after;
            self.selected = target.index();
            return Some(());
        }
        if key.starts_with("copy-") {
            let index = raw.parse::<usize>().ok()?.checked_sub(1)?;
            let (current, choices) = copies(session, before, settings, led);
            if key != current {
                return None;
            }
            *settings = choices.into_iter().nth(index)?.1;
            return Some(());
        }
        let original = before.led(led);
        validate(led, &original).ok()?;
        let mut record = settings.led(led);
        let edits = match key {
            "effect" => {
                let effect = effects().nth(raw.parse().ok()?)?;
                if effect == record.known_effect() {
                    return None;
                }
                if effect == original.known_effect() {
                    original.fields()
                } else {
                    let mut fresh = replacement(led, &original, effect);
                    if record.present() && fresh.present() {
                        fresh.first_led = record.first_led;
                        fresh.led_count = record.led_count;
                    }
                    fresh.fields()
                }
            }
            _ if !record.present() => return None,
            "range" => {
                let (first, count) = raw.split_once(',')?;
                let first = first.parse::<i32>().ok()?;
                let count = count.parse::<i32>().ok()?;
                if first < 0 || count < 1 || first.checked_add(count)? > strip_leds(led) {
                    return None;
                }
                vec![(LedField::FirstLed, first), (LedField::LedCount, count)]
            }
            "first" => vec![(LedField::FirstLed, raw.parse::<i32>().ok()?.checked_sub(1)?)],
            "count" => vec![(LedField::LedCount, raw.parse().ok()?)],
            "source" => {
                let code = LED_SOURCES.get(raw.parse::<usize>().ok()?)?.0;
                if code == LED_SOURCE_NONE {
                    record.flags &= !((FLAG_SPEED_BY_SOURCE | FLAG_BRIGHTNESS_BY_SOURCE) as u16);
                }
                record.source = code as u16;
                record.fields()
            }
            _ => {
                let switches = record
                    .known_effect()
                    .map_or_else(Vec::new, by_source_on_highflow);
                effect_edits(&record, &switches, key, raw)?
            }
        };
        let mut draft = settings.clone();
        for (field, value) in edits {
            let setting = Setting::Led(led, field);
            if draft.get(setting) != value {
                draft.set(setting, value).ok()?;
            }
        }
        *settings = draft;
        Some(())
    }
}
