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
    if !sandboxed() || !path.starts_with("/run/user") {
        return path.to_path_buf();
    }
    path.ancestors()
        .take_while(|base| base.starts_with("/run/user"))
        .find_map(|base| {
            let rest = path.strip_prefix(base).ok()?;
            let host = host_path(base)?;
            Some(if rest.as_os_str().is_empty() {
                host
            } else {
                host.join(rest)
            })
        })
        .unwrap_or_else(|| path.to_path_buf())
}

fn host_path(path: &Path) -> Option<PathBuf> {
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
    let file = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut bytes = vec![0u8; 4096];
    // SAFETY: both names are valid C strings for the length of the call, and
    // `getxattr` writes at most `bytes.len()` bytes into `bytes`.
    let length = unsafe {
        libc::getxattr(
            file.as_ptr(),
            c"user.document-portal.host-path".as_ptr(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
        )
    };
    bytes.truncate(usize::try_from(length).ok()?);
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes))).filter(|host| host.is_absolute())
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
