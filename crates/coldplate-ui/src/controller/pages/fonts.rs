use std::cell::RefCell;
use std::collections::HashMap;

use coldplate_ipc::i18n::{tr, trc_static, trf};
use slint::fontique_012::fontique::{FontInfo, FontStyle, FontWeight, FontWidth};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::super::Controller;
use super::super::props::text_row;
use crate::pages::model::{TextFont, Typeface, ValueLook};
use crate::pages::render::{LETTER, Letters};
use crate::{FontRow, Pages, PropRow};

const OWN_FAMILY: &str = "Noto Sans";
const SMALLEST: f32 = 3.0;
const LARGEST: f32 = 200.0;
const SIZES: [f32; 48] = [
    3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 9.5, 10.0, 11.0, 12.0, 12.5, 13.0, 14.0, 15.0, 16.0, 17.0,
    18.0, 19.0, 20.0, 22.0, 24.0, 26.0, 28.0, 30.0, 32.0, 34.0, 36.0, 38.0, 40.0, 44.0, 48.0, 52.0,
    56.0, 60.0, 64.0, 68.0, 72.0, 76.0, 80.0, 88.0, 96.0, 104.0, 112.0, 120.0, 128.0, 136.0, 144.0,
];

pub(super) struct FontChoice {
    key: String,
    families: Vec<String>,
    faces: Vec<(u16, bool)>,
    installed: bool,
    wanted: (u16, bool),
    before: TextFont,
    font: TextFont,
}

fn weight_name(weight: u16) -> &'static str {
    match weight {
        // i18n: how thick the letters of a font are
        0..=150 => trc_static("font weight", "Thin"),
        // i18n: how thick the letters of a font are
        151..=250 => trc_static("font weight", "Extra light"),
        251..=350 => trc_static("font weight", "Light"),
        // i18n: how thick the letters of a font are: neither light nor bold
        351..=450 => trc_static("font weight", "Regular"),
        // i18n: how thick the letters of a font are: a little more than regular
        451..=550 => trc_static("font weight", "Medium"),
        551..=650 => trc_static("font weight", "Semibold"),
        651..=750 => trc_static("font weight", "Bold"),
        // i18n: how thick the letters of a font are
        751..=850 => trc_static("font weight", "Extra bold"),
        // i18n: how thick the letters of a font are
        _ => trc_static("font weight", "Black"),
    }
}

fn face_name(weight: u16, italic: bool) -> String {
    let named = weight_name(weight);
    if !weight.is_multiple_of(100) {
        let exact = format!("{named} {weight}");
        return if italic {
            trf("{0} Italic", &[&exact])
        } else {
            exact
        };
    }
    match (italic, weight) {
        (false, _) => named.to_string(),
        // i18n: a typeface with slanted letters
        (true, 351..=450) => tr("Italic"),
        // i18n: a typeface with slanted letters: {0} is how thick they are, such as "Bold"
        (true, _) => trf("{0} Italic", &[&named]),
    }
}

fn shown_family(family: &str) -> &str {
    if family.is_empty() {
        OWN_FAMILY
    } else {
        family
    }
}

pub(super) fn font_row(key: &str, label: &str, font: &TextFont) -> PropRow {
    let TextFont {
        typeface,
        weight,
        size,
    } = font;
    let named = format!(
        "{}, {}, {size}",
        shown_family(&typeface.family),
        face_name(*weight, typeface.italic)
    );
    PropRow {
        kind: 25,
        ..text_row(key, label, &named)
    }
}

fn weights(font: &FontInfo) -> Vec<u16> {
    let own = font.weight().value().round().clamp(1.0, 1000.0) as u16;
    let axis = font.axes().iter().find(|axis| axis.tag == *b"wght");
    let Some(axis) = axis.filter(|_| font.has_weight_axis()) else {
        return vec![own];
    };
    let offered: Vec<u16> = (1..=9)
        .map(|step| step * 100)
        .filter(|weight| (axis.min..=axis.max).contains(&f32::from(*weight)))
        .collect();
    if offered.is_empty() {
        vec![own]
    } else {
        offered
    }
}

fn faces_of(family: &str) -> Vec<(u16, bool)> {
    let mut collection = slint::fontique_012::shared_collection();
    let Some(info) = collection.family_by_name(shown_family(family)) else {
        return Vec::new();
    };
    let usual = info
        .fonts()
        .iter()
        .any(|font| font.width() == FontWidth::NORMAL);
    let mut faces: Vec<(u16, bool)> = info
        .fonts()
        .iter()
        .filter(|font| !usual || font.width() == FontWidth::NORMAL)
        .flat_map(|font| {
            let slanted = !matches!(font.style(), FontStyle::Normal);
            let both = !slanted && (font.has_italic_axis() || font.has_slant_axis());
            weights(font).into_iter().flat_map(move |weight| {
                std::iter::once((weight, slanted)).chain(both.then_some((weight, true)))
            })
        })
        .collect();
    if family.is_empty() && faces.iter().all(|(_, italic)| !italic) {
        faces.extend_from_within(..);
        let drawn = faces.len() / 2;
        for (_, italic) in &mut faces[drawn..] {
            *italic = true;
        }
    }
    faces.sort_unstable();
    faces.dedup();
    faces
}

fn families() -> Vec<String> {
    let mut collection = slint::fontique_012::shared_collection();
    let mut names: Vec<String> = collection
        .family_names()
        .filter(|name| !name.is_empty() && !name.starts_with('.') && *name != OWN_FAMILY)
        .map(str::to_string)
        .collect();
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    names.dedup();
    names.insert(0, String::new());
    names
}

fn typed_size(text: &str) -> Option<f32> {
    let size = text.trim().replace(',', ".").parse::<f32>().ok()?;
    let size = (size * 10.0).round() / 10.0;
    size.is_finite().then(|| size.clamp(SMALLEST, LARGEST))
}

fn digits_width(font: &FontInfo, weight: u16) -> Option<f32> {
    let blob = font.load(None)?;
    let data: &[u8] = blob.as_ref();
    let short = |at: usize| {
        let bytes = data.get(at..at.checked_add(2)?)?;
        Some(usize::from(u16::from_be_bytes(bytes.try_into().ok()?)))
    };
    let long = |at: usize| Some((short(at)? << 16) | short(at.checked_add(2)?)?);
    let start = if data.starts_with(b"ttcf") {
        long(12 + 4 * font.index() as usize)?
    } else {
        0
    };
    let table = |tag: &[u8; 4]| {
        (0..short(start + 4)?)
            .map(|record| start + 12 + 16 * record)
            .find(|at| data.get(*at..*at + 4) == Some(tag.as_slice()))
            .and_then(|at| long(at + 8))
    };
    let em = short(table(b"head")? + 18)?;
    let measured = short(table(b"hhea")? + 34)?.checked_sub(1)?;
    let widths = table(b"hmtx")?;
    let letters = font.charmap_index().charmap(data)?;
    let widest = ('0'..='9')
        .filter_map(|digit| letters.map(digit))
        .filter_map(|glyph| short(widths + 4 * measured.min(glyph as usize)))
        .max()?;
    let grown = if font.has_weight_axis() && weight > 500 {
        1.06
    } else {
        1.0
    };
    (em > 0).then(|| (widest as f32 / em as f32 * grown).clamp(LETTER, 2.0))
}

pub(super) fn letter_width(typeface: &Typeface, weight: u16) -> f32 {
    thread_local! {
        static MEASURED: RefCell<HashMap<(Typeface, u16), f32>> = RefCell::default();
    }
    if typeface.family.is_empty() {
        return LETTER;
    }
    let key = (typeface.clone(), weight);
    if let Some(width) = MEASURED.with_borrow(|measured| measured.get(&key).copied()) {
        return width;
    }
    let style = if typeface.italic {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    };
    let width = slint::fontique_012::shared_collection()
        .family_by_name(&typeface.family)
        .and_then(|family| {
            let font = family.match_font(
                FontWidth::NORMAL,
                style,
                FontWeight::new(f32::from(weight)),
                true,
            )?;
            digits_width(font, weight)
        })
        .unwrap_or(LETTER);
    MEASURED.with_borrow_mut(|measured| {
        if measured.len() >= 256 {
            measured.clear();
        }
        measured.insert(key, width);
    });
    width
}

pub(super) fn letters(look: &ValueLook) -> Letters {
    let of = |font: TextFont| letter_width(&font.typeface, font.weight);
    Letters {
        text: letter_width(&look.typeface(), look.weight),
        statistics: of(look.statistics_font()),
        axis: of(look.axis_font()),
    }
}

impl FontChoice {
    fn of(key: &str, mut font: TextFont) -> Self {
        if font.typeface.family.eq_ignore_ascii_case(OWN_FAMILY) {
            font.typeface.family = String::new();
        }
        let faces = faces_of(&font.typeface.family);
        Self {
            key: key.to_string(),
            families: families(),
            installed: !faces.is_empty(),
            faces,
            wanted: (font.weight, font.typeface.italic),
            before: font.clone(),
            font,
        }
    }

    fn place(&self) -> Option<usize> {
        self.families
            .iter()
            .position(|name| name.eq_ignore_ascii_case(&self.font.typeface.family))
    }

    fn take_family(&mut self, place: usize) {
        let Some(family) = self.families.get(place) else {
            return;
        };
        if self.place() == Some(place) {
            return;
        }
        self.font.typeface.family.clone_from(family);
        self.faces = faces_of(family);
        self.installed = !self.faces.is_empty();
        let (weight, italic) = self.wanted;
        let nearest = self
            .faces
            .iter()
            .min_by_key(|(offered, slanted)| (*slanted != italic, offered.abs_diff(weight)));
        if let Some((weight, italic)) = nearest {
            self.font.weight = *weight;
            self.font.typeface.italic = *italic;
        }
    }

    fn name_family(&mut self, family: &str) {
        self.font.typeface.family = family.to_string();
        (self.font.weight, self.font.typeface.italic) = self.wanted;
        self.faces = Vec::new();
        self.installed = false;
    }
}

fn rows(rows: Vec<FontRow>) -> ModelRc<FontRow> {
    ModelRc::new(VecModel::from(rows))
}

impl Controller {
    pub(super) fn open_font(&mut self, key: &str, font: TextFont) {
        let choice = FontChoice::of(key, font);
        let families = choice
            .families
            .iter()
            .map(|family| FontRow {
                name: shown_family(family).into(),
                family: family.as_str().into(),
                weight: 400,
                italic: false,
            })
            .collect();
        let sizes = SIZES
            .iter()
            .map(|size| FontRow {
                name: size.to_string().into(),
                weight: 400,
                ..FontRow::default()
            })
            .collect();
        self.pages.font = Some(choice);
        let Some(window) = self.pages_global() else {
            return;
        };
        let pages = window.global::<Pages>();
        pages.set_font_families(rows(families));
        pages.set_font_sizes(rows(sizes));
        self.show_faces();
        self.show_font();
        pages.set_font_open(true);
    }

    fn show_faces(&self) {
        let (Some(choice), Some(window)) = (&self.pages.font, self.pages_global()) else {
            return;
        };
        let faces = choice
            .faces
            .iter()
            .map(|(weight, italic)| FontRow {
                name: face_name(*weight, *italic).into(),
                family: choice.font.typeface.family.as_str().into(),
                weight: i32::from(*weight),
                italic: *italic,
            })
            .collect();
        window.global::<Pages>().set_font_faces(rows(faces));
    }

    fn show_font(&self) {
        let (Some(choice), Some(window)) = (&self.pages.font, self.pages_global()) else {
            return;
        };
        let place = |place: Option<usize>| place.map_or(-1, |place| place as i32);
        let TextFont {
            typeface,
            weight,
            size,
        } = &choice.font;
        let pages = window.global::<Pages>();
        pages.set_font_family_at(place(choice.place()));
        pages.set_font_face_at(place(
            choice
                .faces
                .iter()
                .position(|face| *face == (*weight, typeface.italic)),
        ));
        pages.set_font_size_at(place(
            SIZES
                .iter()
                .position(|offered| (offered - size).abs() < 0.01),
        ));
        pages.set_font(FontRow {
            name: shown_family(&typeface.family).into(),
            family: if choice.installed {
                typeface.family.as_str().into()
            } else {
                slint::SharedString::new()
            },
            weight: i32::from(*weight),
            italic: typeface.italic,
        });
        pages.set_font_size(*size);
        pages.set_font_size_text(size.to_string().into());
        pages.set_font_missing(!choice.installed);
    }

    pub(in crate::controller) fn choose_font_family(&mut self, place: i32) {
        let (Some(choice), Ok(place)) = (&mut self.pages.font, usize::try_from(place)) else {
            return;
        };
        choice.take_family(place);
        self.show_faces();
        self.show_font();
    }

    pub(in crate::controller) fn type_font_family(&mut self, text: &str) {
        let Some(choice) = &mut self.pages.font else {
            return;
        };
        let typed = text.trim().to_lowercase();
        let names = || {
            choice
                .families
                .iter()
                .map(|family| shown_family(family).to_lowercase())
        };
        let place = names()
            .position(|name| name == typed || typed.is_empty())
            .or_else(|| names().position(|name| name.starts_with(&typed)));
        match place {
            Some(place) => choice.take_family(place),
            None => choice.name_family(text.trim()),
        }
        self.show_faces();
        self.show_font();
    }

    pub(in crate::controller) fn choose_font_face(&mut self, place: i32) {
        if let Some(choice) = &mut self.pages.font
            && let Some((weight, italic)) = usize::try_from(place)
                .ok()
                .and_then(|place| choice.faces.get(place).copied())
        {
            choice.wanted = (weight, italic);
            choice.font.weight = weight;
            choice.font.typeface.italic = italic;
            self.show_font();
        }
    }

    pub(in crate::controller) fn choose_font_size(&mut self, place: i32) {
        let size = usize::try_from(place)
            .ok()
            .and_then(|place| SIZES.get(place).copied());
        self.take_font_size(size);
    }

    pub(in crate::controller) fn type_font_size(&mut self, text: &str) {
        let before = self.pages.font.as_ref().map(|choice| choice.before.size);
        self.take_font_size(typed_size(text).or(before));
    }

    fn take_font_size(&mut self, size: Option<f32>) {
        if let (Some(choice), Some(size)) = (&mut self.pages.font, size) {
            choice.font.size = size;
            self.show_font();
        }
    }

    pub(in crate::controller) fn finish_font(&mut self, keep: bool) {
        let choice = self.pages.font.take();
        if let Some(window) = self.pages_global() {
            window.global::<Pages>().set_font_open(false);
        }
        if let Some(choice) = choice
            && keep
            && choice.font != choice.before
        {
            self.take_font(&choice.key, choice.font);
        }
    }

    fn take_font(&mut self, key: &str, font: TextFont) {
        if let Some(mut element) = self.edited_element().cloned() {
            element.look.set_font(key, font);
            self.store_edited(element);
        }
    }
}
