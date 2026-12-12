use std::rc::Rc;

use coldplate_ipc::highflow::lighting::{local, replacement, validate};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::highflow::{LED_SOURCES, LedController, Setting, Settings, strip_leds};
use coldplate_proto::octo::{
    Effect, FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE, LED_SOURCE_NONE, LedField, LedRecord,
};
use slint::{Model, VecModel};

use super::super::props::{heading_row, note_row, number_row, picker_row, refusing, sync_props};
use super::super::rgbpx::{
    effect_description, effect_edits, effect_name, effect_rows, follow_rows,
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

fn source(raw: i32) -> String {
    match raw {
        LED_SOURCE_NONE => tr("None"),
        0 => tr("Flow"),
        1 => tr("Coolant temperature"),
        2 => tr("External temperature"),
        3 => tr("Conductivity"),
        4 => tr("Water quality"),
        5 => tr("Dissipated power"),
        6..=13 => trf("Software sensor {0}", &[&(raw - 5)]),
        28 => tr("Sound"),
        _ => trf("Unknown value {0}", &[&raw]),
    }
}

fn controls(led: LedController, record: &LedRecord) -> Vec<PropRow> {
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
    effect_rows(record, effect, &mut rows);
    rows.push(heading_row(&tr("Data Source")));
    let labels: Vec<_> = LED_SOURCES.iter().map(|&(code, _)| source(code)).collect();
    let options: Vec<_> = labels.iter().map(String::as_str).collect();
    let index = LED_SOURCES
        .iter()
        .position(|&(code, _)| code == i32::from(record.source))
        .unwrap_or(0);
    rows.push(picker_row("source", &tr("Data source"), &options, index));
    follow_rows(record, effect, &mut rows);
    rows
}

fn row_value(row: &PropRow) -> Option<String> {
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

pub(super) fn summary(before: &Settings, after: &Settings) -> String {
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
        let old = controls(led, &a);
        let new = controls(led, &b);
        let mut details = Vec::new();
        for row in &new {
            let Some(value) = row_value(row) else {
                continue;
            };
            let from = old
                .iter()
                .find(|r| {
                    r.key == row.key
                        && (a.effect == b.effect
                            || matches!(row.key.as_str(), "effect" | "first" | "count" | "source"))
                })
                .and_then(row_value);
            match from {
                Some(was) if was == value => (),
                Some(was) => details.push(trf("{0}  {1} → {2}", &[&row.label, &was, &value])),
                None => details.push(trf("{0}  {1}", &[&row.label, &value])),
            }
        }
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
        lines.push(trf("{0} · {1}", &[&name(led), &title(&b)]));
        lines.extend(details);
    }
    lines.join("\n")
}

impl Editor {
    pub(super) fn show(&self, setup: &mut FlowSetup, before: &Settings, settings: &Settings) {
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
                            "Data source · {0}",
                            &[&source(i32::from(record.source))],
                        )),
                    ],
                    Ok(()) => controls(led, &record),
                };
                colours.extend(
                    rows.iter()
                        .filter(|row| row.kind == 4)
                        .map(|row| row.colour),
                );
                sync_props(&self.controls, rows);
                setup.fields = self.controls.clone().into();
            }
            lights.push(QuadroLight {
                name: name(led).into(),
                effect: title(&record).into(),
                first: record.first_led.into(),
                count: if record.present() {
                    record.led_count.into()
                } else {
                    0
                },
                colours: colours.as_slice().into(),
            });
        }
        setup.lights = lights.as_slice().into();
    }

    pub(super) fn edit(
        &mut self,
        before: &Settings,
        settings: &mut Settings,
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
            _ => effect_edits(&record, key, raw)?,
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
