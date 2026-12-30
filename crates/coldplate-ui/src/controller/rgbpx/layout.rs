use std::cell::Cell;
use std::rc::Rc;

use coldplate_ipc::i18n::tr;
use coldplate_proto::octo::{Effect, LedController, Limits};
use slint::{ModelRc, VecModel};

use super::super::props::splice_props;
use crate::pages::palette::{Colour, page_colour};
use crate::{Octo, PropRow};

const COLOUR_LIST: i32 = 14;
pub(super) const SOURCE: i32 = 15;
const FOLD: i32 = 16;
const CURVE: i32 = 17;
const BARS: [&str; LedController::COUNT] = [
    "Color21", "Color22", "Color14", "Color24", "Color25", "Color23", "Color34", "Color4",
    "Color28", "Color51", "Color10", "Color5",
];

pub(super) fn bar_colour(controller: LedController) -> Colour {
    page_colour(BARS[controller.index()]).unwrap_or(Colour::rgb(0x7F_7F7F))
}

/// Whether a part between two limits is too narrow on the bar to click.
pub(super) fn crowded(low: i16, high: i16, limits: &[i16]) -> bool {
    let (low, high) = (i32::from(low), i32::from(high));
    let mut start = low;
    high <= low
        || limits
            .iter()
            .map(|limit| i32::from(*limit).clamp(low, high))
            .chain([high])
            .any(|end| (end - std::mem::replace(&mut start, end)) * 25 < high - low)
}

#[derive(Default)]
pub(super) struct Columns {
    top: Rc<VecModel<PropRow>>,
    wheel: Rc<VecModel<PropRow>>,
    main: Rc<VecModel<PropRow>>,
    side: Rc<VecModel<PropRow>>,
    colours: Rc<VecModel<PropRow>>,
    places: Rc<VecModel<PropRow>>,
    limits: Rc<VecModel<PropRow>>,
    parts: Rc<VecModel<PropRow>>,
    ends: Rc<VecModel<PropRow>>,
    speed_curve: Rc<VecModel<PropRow>>,
    brightness_curve: Rc<VecModel<PropRow>>,
    unfolded: Cell<bool>,
}

impl Columns {
    pub(super) fn attach(&self, octo: &Octo<'_>) {
        octo.set_led_top(ModelRc::from(self.top.clone()));
        octo.set_led_wheel(ModelRc::from(self.wheel.clone()));
        octo.set_led_main(ModelRc::from(self.main.clone()));
        octo.set_led_side(ModelRc::from(self.side.clone()));
        octo.set_led_colours(ModelRc::from(self.colours.clone()));
        octo.set_led_places(ModelRc::from(self.places.clone()));
        octo.set_led_limits(ModelRc::from(self.limits.clone()));
        octo.set_led_parts(ModelRc::from(self.parts.clone()));
        octo.set_led_limit_ends(ModelRc::from(self.ends.clone()));
        octo.set_led_speed_curve(ModelRc::from(self.speed_curve.clone()));
        octo.set_led_brightness_curve(ModelRc::from(self.brightness_curve.clone()));
    }

    pub(super) fn unfold(&self) {
        self.unfolded.set(!self.unfolded.get());
    }

    pub(super) fn show(
        &self,
        effect: Option<Effect>,
        mut main: Vec<PropRow>,
        mut side: Vec<PropRow>,
        places: Vec<PropRow>,
    ) {
        let limits = effect
            .filter(|effect| *effect != Effect::SoundBars)
            .and_then(Effect::limits);
        let mut take = |wanted: &dyn Fn(&Limits, &str) -> bool| -> Vec<PropRow> {
            limits.map_or_else(Vec::new, |limits| {
                main.extract_if(.., |row| wanted(&limits, &row.key))
                    .collect()
            })
        };
        let number = |key: &str, prefix: &str| key.strip_prefix(prefix)?.parse::<usize>().ok();
        splice_props(
            &self.ends,
            take(&|limits, key| {
                number(key, "p").is_some_and(|p| p == limits.minimum || p == limits.maximum)
            }),
        );
        splice_props(
            &self.limits,
            take(&|limits, key| {
                number(key, "p")
                    .is_some_and(|p| (limits.first..limits.first + limits.most).contains(&p))
            }),
        );
        splice_props(
            &self.parts,
            take(&|limits, key| {
                number(key, "colour").is_some_and(|slot| slot >= limits.first_colour)
            }),
        );
        take(&|_, key| key == "add-limit" || key == "remove-limit");
        let colours = effect.map_or_else(Vec::new, |effect| list_colours(effect, &mut main));
        let wheel: Vec<PropRow> = main
            .extract_if(.., |row| row.key == "colour0" && row.on)
            .collect();
        let beside = |row: &PropRow| match effect {
            _ if !wheel.is_empty() => true,
            Some(Effect::ColourGradient) => row.key == "p2" || row.key == "flag16",
            _ => false,
        };
        let moved: Vec<PropRow> = main.extract_if(.., |row| beside(row)).collect();
        if side.first().is_some_and(|row| row.kind == SOURCE) {
            self.fold(&mut side);
            splice_props(&self.speed_curve, take_curve(&mut side, "speed-", 0));
            splice_props(
                &self.brightness_curve,
                take_curve(&mut side, "brightness-", 1),
            );
        }
        let mut top = Vec::new();
        if effect == Some(Effect::ColourSwitch) {
            top = side
                .extract_if(.., |row| {
                    row.kind == SOURCE
                        || row.kind == FOLD
                        || row.key == "rising"
                        || row.key == "falling"
                })
                .collect();
            main.reverse();
            main.append(&mut side);
            std::mem::swap(&mut main, &mut side);
        }
        side.extend(moved);
        splice_props(&self.top, top);
        splice_props(&self.wheel, wheel);
        splice_props(&self.colours, colours);
        splice_props(&self.main, main);
        splice_props(&self.side, side);
        splice_props(&self.places, places);
    }

    fn fold(&self, rows: &mut Vec<PropRow>) {
        let folded = |row: &PropRow| row.key == "rising" || row.key == "falling";
        let Some(place) = rows.iter().position(folded) else {
            return;
        };
        let open = self.unfolded.get();
        if !open {
            rows.retain(|row| !folded(row));
        }
        rows.insert(
            place,
            PropRow {
                key: "unfold".into(),
                // i18n: a heading that opens the two sliders that slow down rising and falling values
                label: tr("Attenuation").into(),
                kind: FOLD,
                on: open,
                ..PropRow::default()
            },
        );
    }
}

fn take_curve(rows: &mut Vec<PropRow>, prefix: &str, number: i32) -> Vec<PropRow> {
    let Some(place) = rows.iter().position(|row| row.key.starts_with(prefix)) else {
        return Vec::new();
    };
    let label = rows[place - 1].label.clone();
    let curve = rows
        .extract_if(.., |row| row.key.starts_with(prefix))
        .collect();
    rows.insert(
        place,
        PropRow {
            key: prefix.into(),
            label,
            kind: CURVE,
            number,
            ..PropRow::default()
        },
    );
    curve
}

fn list_colours(effect: Effect, rows: &mut Vec<PropRow>) -> Vec<PropRow> {
    let first = match (effect.colour_list(), effect) {
        (Some(list), _) => list.first,
        (None, Effect::Scanner | Effect::Laser | Effect::Flame) => 1,
        _ => return Vec::new(),
    };
    let slot = |key: &str| key.strip_prefix("colour")?.parse::<usize>().ok();
    let listed = |row: &PropRow| slot(&row.key).is_some_and(|slot| slot >= first);
    let Some(place) = rows.iter().position(listed) else {
        return Vec::new();
    };
    let mut colours: Vec<PropRow> = rows.extract_if(.., |row| listed(row)).collect();
    for button in rows.extract_if(.., |row| row.key.starts_with("remove-colour")) {
        if let Some(colour) = colours
            .iter_mut()
            .find(|colour| button.key.strip_prefix("remove-") == Some(colour.key.as_str()))
        {
            // The colour panel shows its bin for `refuse`, named by `help`.
            colour.refuse = true;
            colour.help = button.label;
        }
    }
    let can_add = rows.extract_if(.., |row| row.key == "add-colour").count() > 0;
    rows.insert(
        place,
        PropRow {
            key: "colours".into(),
            label: tr("Colours").into(),
            kind: COLOUR_LIST,
            on: can_add,
            ..PropRow::default()
        },
    );
    colours
}
