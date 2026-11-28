use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;

pub fn folder() -> Option<PathBuf> {
    user_folder("XDG_PICTURES_DIR", "Pictures")
}

pub fn exports_folder() -> Option<PathBuf> {
    user_folder("XDG_DOCUMENTS_DIR", "Documents")
}

fn user_folder(key: &str, fallback: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let folder = [config, home.join(".config")]
        .iter()
        .find_map(|folder| {
            let text = fs::read_to_string(folder.join("user-dirs.dirs")).ok()?;
            named_in(&text, key, &home)
        })
        .unwrap_or_else(|| home.join(fallback));
    Some(folder.join("Coldplate"))
}

fn named_in(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let prefix = format!("{key}=");
    let line = text
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix(prefix.as_str()))?;
    let value = line.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    (path.is_absolute() && path != home).then_some(path)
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
