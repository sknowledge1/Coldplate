#![no_main]
#![allow(dead_code)]

#[path = "../../crates/coldplate-ui/src/pages/drawing.rs"]
mod drawing;
#[path = "../../crates/coldplate-ui/src/pages/layout_code.rs"]
mod layout_code;
#[path = "../../crates/coldplate-ui/src/pages/model.rs"]
mod model;
#[path = "../../crates/coldplate-ui/src/pages/page_file.rs"]
mod page_file;
#[path = "../../crates/coldplate-ui/src/pages/page_import.rs"]
mod page_import;
#[path = "../../crates/coldplate-ui/src/pages/palette.rs"]
mod palette;
#[path = "../../crates/coldplate-ui/src/pages/render.rs"]
mod render;
#[path = "../../crates/coldplate-ui/src/pages/ring.rs"]
mod ring;
#[path = "../../crates/coldplate-ui/src/pages/sensor_import.rs"]
mod sensor_import;
#[path = "../../crates/coldplate-ui/src/pages/xaml.rs"]
mod xaml;

use std::sync::LazyLock;

use coldplate_ipc::{InputValue, VirtualSensor};
use libfuzzer_sys::fuzz_target;

static INPUTS: LazyLock<Vec<InputValue>> = LazyLock::new(|| {
    serde_json::from_str(
        r#"[{"id": "a", "name": "Fan"}, {"id": "b-1", "name": "Room"}, {"id": "C2", "name": "fan"}]"#,
    )
    .expect("made-up inputs")
});

static SENSORS: LazyLock<Vec<VirtualSensor>> = LazyLock::new(|| {
    serde_json::from_str(r#"[{"id": "a", "name": "Fan"}, {"id": "v", "name": "Water"}]"#)
        .expect("made-up sensors")
});

fn known() -> page_import::Known<'static> {
    page_import::Known {
        inputs: &INPUTS,
        sensors: &SENSORS,
    }
}

fn draw(elements: &[model::Element]) {
    let shown = render::Shown {
        letters: render::Letters::default(),
        title: "Fan 1",
        number: "42.5",
        unit: "%",
        statistics: None,
        decimals: 1,
    };
    for element in elements {
        match &element.look {
            model::Look::Drawing { node, .. } => {
                let times: Vec<_> = node
                    .times()
                    .into_iter()
                    .map(|part| (part, "22:06".to_owned()))
                    .collect();
                for roomy in [false, true] {
                    let bound = drawing::Bound {
                        name: "Fan 1",
                        value: Some(42.5),
                        unit: "%",
                        decimals: 1,
                        language: 0,
                        times: &times,
                        roomy,
                    };
                    let _ = drawing::lay_out(node, element.w, element.h, &bound);
                }
            }
            model::Look::Value(look) if look.style == model::Style::Chart => {
                for readings in [&[][..], &[Some(42.5), Some(42.5)][..]] {
                    let _ = render::chart(look, element.w, element.h, &shown, readings, &[]);
                }
            }
            _ => {}
        }
    }
}

const KINDS: [&str; 7] = [
    "SettingsDataItem",
    "SettingsGauge",
    "SettingsSingleValue",
    "SettingsName",
    "SettingsLogData",
    "SettingsInputControl",
    "SettingsXamlItem",
];

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn templated(choice: u8, id: &str, name: &str) -> String {
    let kind = KINDS[usize::from(choice) % KINDS.len()];
    let folder = if choice & 0x80 == 0 {
        ("inputs", "input")
    } else {
        ("virtualsensors", "virtual")
    };
    let (id, name) = (escape(id), escape(name));
    format!(
        "<SettingsGroup><Name>{name}</Name><Items>\
         <SettingsItem type=\"{kind}\">\
         <connection>service_data:host:data\\sensor\\{}/{id}\\Name</connection>\
         <Title>{name}</Title><FallbackName>{name}</FallbackName><InputId>{id}</InputId>\
         <ControllerId>{id}</ControllerId></SettingsItem>\
         <SettingsItem type=\"{kind}\"><connection>coldplate:host:host/{}/{id}</connection>\
         <FallbackName>{name}</FallbackName></SettingsItem>\
         </Items></SettingsGroup>",
        folder.0, folder.1
    )
}

fn import(text: &str) {
    if let Ok(imported) = page_import::import(text, known()) {
        let _ = imported.remarks();
        draw(&imported.page.elements);
    }
}

fuzz_target!(|input: (&str, u8, &str, &str)| {
    let (text, choice, id, name) = input;
    import(&templated(choice, id, name));
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('{') {
        let _ = model::PagesFile::is_newer(trimmed);
        if let Ok(file) = model::PagesFile::parse(trimmed) {
            for page in &file.pages {
                draw(&page.elements);
            }
        }
        if let Ok(mut exchange) = serde_json::from_str::<model::Exchange>(trimmed) {
            for element in &mut exchange.elements {
                element.upgrade_unversioned();
                element.settle();
            }
            draw(&exchange.elements);
        }
        return;
    }
    import(trimmed);
    if let Ok(imported) = sensor_import::import(trimmed, known(), &|_| None) {
        let _ = imported.remarks();
    }
    let drawn = layout_code::read(
        &model::LayoutCode {
            text: text.to_owned(),
            ..Default::default()
        },
        &[],
    );
    assert!(layout_code::pictures(&drawn.node).is_empty());
    let _ = drawing::lay_out(&drawn.node, 200.0, 100.0, &drawing::Bound::default());
    if let Some(tidied) = layout_code::tidy(text) {
        assert_eq!(layout_code::tidy(&tidied).as_ref(), Some(&tidied));
    }
    if let Ok(translated) = xaml::translate(
        trimmed,
        xaml::Defaults {
            size: 12.0,
            colour: palette::Colour::WHITE,
        },
    ) {
        let _ = xaml::draws_something(&translated.node);
        let _ = drawing::lay_out(&translated.node, 200.0, 100.0, &drawing::Bound::default());
    }
});
