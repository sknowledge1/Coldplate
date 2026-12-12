use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;

#[derive(Clone, Serialize)]
pub(super) struct Outline {
    pub product_id: u16,
    firmware: u16,
    data_version: u16,
    items: std::collections::BTreeMap<&'static str, usize>,
    other_items: usize,
}

pub(super) fn read(path: &Path) -> io::Result<Outline> {
    const LIMIT: usize = 2_000_000;
    let invalid =
        || io::Error::other("Cannot read this device backup. No file contents were included.");
    let file = File::open(path).map_err(|_| invalid())?;
    if !file.metadata().is_ok_and(|info| info.is_file()) {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.len() > LIMIT {
        return Err(invalid());
    }
    let xml = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 4096,
            ..Default::default()
        },
    )
    .map_err(|_| invalid())?;
    let root = doc.root_element();
    if !root.has_tag_name("DeviceBackup") {
        return Err(invalid());
    }
    let field = |name: &str| {
        root.children()
            .find(|x| x.has_tag_name(name))
            .and_then(|x| x.text())
            .ok_or_else(invalid)
    };
    let product_id = match field("DeviceType")?.to_ascii_lowercase().as_str() {
        "octo" => 0xf011,
        "quadro" => 0xf00d,
        "aquaero" | "aquaero5" | "aquaero6" => 0xf001,
        "d5next" => 0xf00e,
        "highflownext" => 0xf012,
        "farbwerk360" => 0xf010,
        "leakshield" => 0xf014,
        _ => return Err(invalid()),
    };
    let mut outline = Outline {
        product_id,
        firmware: field("Software")?.parse().map_err(|_| invalid())?,
        data_version: field("DataVersion")?.parse().map_err(|_| invalid())?,
        items: Default::default(),
        other_items: 0,
    };
    let data = root
        .children()
        .find(|x| x.has_tag_name("Data"))
        .ok_or_else(invalid)?;
    for item in data.children().filter(|x| x.has_tag_name("DeviceDataItem")) {
        let value = |name: &str| {
            item.children()
                .find(|x| x.has_tag_name(name))
                .and_then(|x| x.text())
        };
        let key = match value("Name") {
            Some("settings") => "settings",
            Some("flash") => "flash",
            _ => {
                outline.other_items += 1;
                continue;
            }
        };
        let encoded: String = value("Data")
            .ok_or_else(invalid)?
            .split_ascii_whitespace()
            .collect();
        let size = STANDARD.decode(encoded).map_err(|_| invalid())?.len();
        if size == 0 || outline.items.insert(key, size).is_some() {
            return Err(invalid());
        }
    }
    if outline.items.is_empty() {
        return Err(invalid());
    }
    Ok(outline)
}
