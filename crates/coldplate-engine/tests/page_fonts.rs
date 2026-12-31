#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/drawing.rs"]
mod drawing;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/model.rs"]
mod model;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/palette.rs"]
mod palette;
#[expect(dead_code, reason = "the window uses the rest")]
#[path = "../../coldplate-ui/src/pages/ring.rs"]
mod ring;

use model::{Look, NameLook, RingLook, TextFont, Typeface, ValueLook};

fn slanted(family: &str, size: f32) -> TextFont {
    TextFont {
        typeface: Typeface {
            family: family.into(),
            italic: true,
        },
        weight: 700,
        size,
    }
}

fn restarted(look: &Look) -> Look {
    let kept = serde_json::to_string(look).expect("a page to save");
    serde_json::from_str(&kept).expect("the saved page")
}

#[test]
fn a_look_without_a_chosen_font_is_saved_as_before() {
    for look in [
        Look::Value(ValueLook::default()),
        Look::Ring(RingLook::default()),
        Look::Name(NameLook::default()),
    ] {
        let kept = serde_json::to_string(&look).expect("a page to save");
        assert!(!kept.contains("typeface"), "{kept}");
        assert!(!kept.contains("italic"), "{kept}");
        assert_eq!(restarted(&look), look);
    }
}

#[test]
fn every_text_of_an_element_keeps_its_own_font() {
    for (mut look, keys) in [
        (
            Look::Value(ValueLook::default()),
            &["font", "statistics-font", "axis-font"][..],
        ),
        (
            Look::Ring(RingLook::default()),
            &["title-font", "value-font", "unit-font", "range-font"][..],
        ),
        (Look::Name(NameLook::default()), &["font"][..]),
    ] {
        for (size, key) in (9..).zip(keys) {
            look.set_font(key, slanted(key, size as f32 + 0.5));
        }
        let look = restarted(&look);
        for (size, key) in (9..).zip(keys) {
            assert_eq!(look.font(key), Some(slanted(key, size as f32 + 0.5)));
        }
        assert_eq!(look.font("icon-font"), None);
    }
}

#[test]
fn statistics_and_axes_follow_the_main_font_until_they_have_their_own() {
    let mut look = Look::Value(ValueLook::default());
    look.set_font("font", slanted("Serif", 40.0));
    for key in ["statistics-font", "axis-font"] {
        let font = look.font(key).expect("a font");
        assert_eq!(font.typeface.family, "Serif");
        assert!(font.typeface.italic);
        assert!(font.size < 40.0);
    }
}
