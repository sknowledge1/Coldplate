use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;

pub fn sandboxed() -> bool {
    std::env::var_os("FLATPAK_ID").is_some()
}

pub fn folder() -> Option<PathBuf> {
    Some(pictures()?.join("Coldplate"))
}

pub fn pictures() -> Option<PathBuf> {
    coldplate_ipc::folders::user_folder("XDG_PICTURES_DIR", "Pictures")
}

pub fn shown(path: &Path) -> PathBuf {
    coldplate_engine::portal::outside(path)
}

pub fn file_name(when: NaiveDateTime) -> String {
    format!(
        "coldplate_{}_{}.png",
        env!("CARGO_PKG_VERSION"),
        when.format("%Y-%m-%d_%H-%M-%S")
    )
}

pub fn save(
    folder: &Path,
    when: NaiveDateTime,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = file_name(when);
    let mut path = folder.join(&name);
    let stem = name.trim_end_matches(".png");
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{stem}_{number}.png"));
        number += 1;
    }
    let mut pixels = rgba.to_vec();
    for alpha in pixels.iter_mut().skip(3).step_by(4) {
        *alpha = 0xFF;
    }
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(&path)?), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .map_err(io::Error::other)?;
    Ok(path)
}
