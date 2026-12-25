use coldplate_ipc::SettingChange;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{EffectCopy, EffectSlot, Placed, SlotChange, SlotRestore, check_led};
use coldplate_proto::octo::{Hsv, STRIP_LEDS};
use coldplate_proto::quadro::{LedController, Lighting, Settings, SingleColour, Template};

use super::super::Edit;
use super::can_edit;
use crate::controller::props::note_row;
use crate::{App, PropRow};

pub(super) fn free_slot(settings: &Settings) -> Option<LedController> {
    LedController::all().find(|&led| settings.led(led) == SingleColour::empty_slot())
}

pub(super) fn duplicate_key(session: i32, from: LedController, to: LedController) -> String {
    format!("duplicate-{session}-{}-{}", from.number(), to.number())
}

pub(super) fn copy_key(session: i32, from: LedController, to: LedController) -> String {
    format!("copy-{session}-{}-{}", from.number(), to.number())
}

pub(super) fn remove_key(session: i32, led: LedController) -> String {
    format!("remove-effect-{session}-{}", led.number())
}

pub(in crate::controller::quadro) fn slot_changes(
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

pub(super) fn add_target(app: &App, edit: &Edit, led: LedController) -> Option<LedController> {
    if !app.get_can_change_quadro_slot() || edit.before != edit.after {
        return None;
    }
    if edit.before.led(led) == SingleColour::empty_slot() {
        return Some(led);
    }
    free_slot(&edit.before)
}

fn removable(app: &App, settings: &Settings, led: LedController) -> bool {
    if app.get_can_set_quadro_effects() {
        (EffectSlot { led, effect: None }).apply(settings).is_ok()
    } else {
        app.get_can_copy_quadro_effects() && (EffectCopy { led, of: None }).apply(settings).is_ok()
    }
}

#[derive(Default)]
pub(super) struct SlotKeys {
    pub(super) duplicate: String,
    pub(super) remove: String,
}

pub(super) fn slot_keys(app: &App, edit: &Edit, led: LedController) -> SlotKeys {
    let settings = &edit.before;
    let record = settings.led(led);
    let Some(effect) = Lighting::of(&record).filter(|&effect| can_edit(app, effect)) else {
        return SlotKeys::default();
    };
    if edit.before != edit.after {
        return SlotKeys::default();
    }
    let session = app.get_setup_session();
    let target = free_slot(settings);
    if SingleColour::from_record(&record).is_some() {
        if !app.get_can_change_quadro_slot() {
            return SlotKeys::default();
        }
        return SlotKeys {
            duplicate: target
                .map(|to| duplicate_key(session, led, to))
                .unwrap_or_default(),
            remove: "remove".into(),
        };
    }
    let single = effect == Lighting::Single;
    let removable = if single {
        app.get_can_set_quadro_effects() && check_led(settings, led).is_ok()
    } else {
        removable(app, settings, led)
    };
    SlotKeys {
        duplicate: target
            .filter(|&to| {
                !single
                    && app.get_can_copy_quadro_effects()
                    && EffectCopy::duplicate(settings, led, to).is_ok()
            })
            .map(|to| copy_key(session, led, to))
            .unwrap_or_default(),
        remove: if removable {
            remove_key(session, led)
        } else {
            String::new()
        },
    }
}

pub(super) fn slot_hurdle(app: &App, clean: bool) -> Option<PropRow> {
    if !app.get_can_change_quadro_slot() {
        Some(note_row(&tr(
            "Update the Coldplate service to add, duplicate or remove a single colour.",
        )))
    } else if !clean {
        Some(note_row(&tr(
            "Save or discard your edits before adding, duplicating or removing a controller.",
        )))
    } else {
        None
    }
}

pub(super) fn copy_rows(app: &App, edit: &Edit, led: LedController) -> Vec<PropRow> {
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
    let mut rows = Vec::new();
    match free_slot(settings) {
        Some(target) if EffectCopy::duplicate(settings, led, target).is_err() => {
            rows.push(note_row(&tr(
                "Check the range, thresholds and colours before duplicating this effect.",
            )));
        }
        Some(_) => {}
        None => rows.push(note_row(&tr("No empty slot is available for a copy."))),
    }
    if let Some(twin) = settings.twin(led)
        && removable(app, settings, led)
    {
        rows.push(note_row(&trf(
            "LED controller {0} holds the same effect, so either can be removed.",
            &[&twin.number()],
        )));
    }
    if !app.get_can_set_quadro_effects() {
        rows.push(note_row(&tr(
            "Update the Coldplate service to choose another effect or remove a unique one.",
        )));
    }
    rows
}

pub(super) fn new_colour(settings: &Settings) -> SingleColour {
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

pub(super) fn with_template(
    before: &Settings,
    led: LedController,
    template: Template,
) -> Result<Settings, String> {
    if before.led(led) != SingleColour::empty_slot() {
        return EffectSlot::replaced(before, led, template).apply(before);
    }
    let single = new_colour(before);
    if template == Template::Single {
        return SlotChange {
            led,
            single: Some(single),
        }
        .apply(before);
    }
    let room = u8::try_from(STRIP_LEDS).unwrap_or(u8::MAX) - single.first_led;
    EffectSlot {
        led,
        effect: Some(Placed {
            template,
            first_led: single.first_led,
            led_count: template.record().led_count.min(room),
        }),
    }
    .apply(before)
}
