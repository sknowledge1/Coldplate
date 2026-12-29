use std::rc::Rc;

use coldplate_ipc::i18n::tr;
use coldplate_proto::octo::{Effect, LedController};
use slint::{ModelRc, VecModel};

use super::super::props::splice_props;
use crate::pages::palette::{Colour, page_colour};
use crate::{Octo, PropRow};

const COLOUR_LIST: i32 = 14;
const BARS: [&str; LedController::COUNT] = [
    "Color21", "Color22", "Color14", "Color24", "Color25", "Color23", "Color34", "Color4",
    "Color28", "Color51", "Color10", "Color5",
];

pub(super) fn bar_colour(controller: LedController) -> Colour {
    page_colour(BARS[controller.index()]).unwrap_or(Colour::rgb(0x7F_7F7F))
}

#[derive(Default)]
pub(super) struct Columns {
    wheel: Rc<VecModel<PropRow>>,
    main: Rc<VecModel<PropRow>>,
    side: Rc<VecModel<PropRow>>,
    colours: Rc<VecModel<PropRow>>,
    places: Rc<VecModel<PropRow>>,
}

impl Columns {
    pub(super) fn attach(&self, octo: &Octo<'_>) {
        octo.set_led_wheel(ModelRc::from(self.wheel.clone()));
        octo.set_led_main(ModelRc::from(self.main.clone()));
        octo.set_led_side(ModelRc::from(self.side.clone()));
        octo.set_led_colours(ModelRc::from(self.colours.clone()));
        octo.set_led_places(ModelRc::from(self.places.clone()));
    }

    pub(super) fn show(
        &self,
        effect: Option<Effect>,
        mut main: Vec<PropRow>,
        mut side: Vec<PropRow>,
        places: Vec<PropRow>,
    ) {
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
        let after = side.len().min(1);
        side.splice(after..after, moved);
        splice_props(&self.wheel, wheel);
        splice_props(&self.colours, colours);
        splice_props(&self.main, main);
        splice_props(&self.side, side);
        splice_props(&self.places, places);
    }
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
