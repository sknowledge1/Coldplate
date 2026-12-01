use std::fs;
use std::io;
use std::path::PathBuf;

use coldplate_ipc::i18n::{tr, tr_static};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Finish {
    #[default]
    Copper,
    Black,
    White,
}

macro_rules! art {
    ($finish:literal, $file:literal) => {
        concat!(
            "../../../assets/icons/flow-window/",
            $finish,
            "/hicolor/",
            $file
        )
    };
}

impl Finish {
    pub const ALL: [Self; 3] = [Self::Copper, Self::Black, Self::White];

    pub fn name(self) -> &'static str {
        match self {
            // i18n: a finish of Coldplate's icon
            Self::Copper => tr_static("Copper"),
            // i18n: a finish of Coldplate's icon
            Self::Black => tr_static("Black"),
            // i18n: a finish of Coldplate's icon
            Self::White => tr_static("White"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Copper => "copper",
            Self::Black => "black",
            Self::White => "white",
        }
    }

    fn png(self) -> &'static [u8] {
        match self {
            Self::Copper => include_bytes!(art!(
                "copper",
                "64x64/apps/io.github.sknowledge1.Coldplate.png"
            )),
            Self::Black => include_bytes!(art!(
                "black",
                "64x64/apps/io.github.sknowledge1.Coldplate.png"
            )),
            Self::White => include_bytes!(art!(
                "white",
                "64x64/apps/io.github.sknowledge1.Coldplate.png"
            )),
        }
    }

    fn svg(self) -> &'static str {
        match self {
            Self::Copper => include_str!(art!(
                "copper",
                "scalable/apps/io.github.sknowledge1.Coldplate.svg"
            )),
            Self::Black => include_str!(art!(
                "black",
                "scalable/apps/io.github.sknowledge1.Coldplate.svg"
            )),
            Self::White => include_str!(art!(
                "white",
                "scalable/apps/io.github.sknowledge1.Coldplate.svg"
            )),
        }
    }

    pub fn pixels(self) -> Option<(u32, u32, Vec<u8>)> {
        let decoder = png::Decoder::new(io::Cursor::new(self.png()));
        let mut reader = decoder.read_info().ok()?;
        let mut pixels = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut pixels).ok()?;
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return None;
        }
        pixels.truncate(info.buffer_size());
        Some((info.width, info.height, pixels))
    }
}

fn own_icon_file() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(
        home.join(".local/share/icons/hicolor/scalable/apps")
            .join(format!("{}.svg", crate::APP_ID)),
    )
}

pub fn desktop_finish() -> Finish {
    let written = own_icon_file().and_then(|file| fs::read_to_string(file).ok());
    Finish::ALL
        .into_iter()
        .find(|finish| written.as_deref() == Some(finish.svg()))
        .unwrap_or_default()
}

pub fn set_desktop_finish(finish: Finish) -> io::Result<()> {
    let file = own_icon_file().ok_or_else(|| {
        // i18n: why a file could not be written, said after a sentence that ends in a colon
        io::Error::other(tr("the home folder is not known"))
    })?;
    if finish == Finish::default() {
        return match fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(&file, finish.svg())
}

pub fn announce() {
    use std::process::{Command, Stdio};
    let signals: [(&str, &str, &[&str]); 2] = [
        ("/KIconLoader", "org.kde.KIconLoader.iconChanged", &["0"]),
        (
            "/KGlobalSettings",
            "org.kde.KGlobalSettings.notifyChange",
            &["4", "0"],
        ),
    ];
    let sandboxed = std::env::var_os("FLATPAK_ID").is_some();
    for (path, signal, values) in signals {
        let mut command = if sandboxed {
            let mut command = Command::new("flatpak-spawn");
            command.args(["--host", "gdbus"]);
            command
        } else {
            Command::new("gdbus")
        };
        let _ = command
            .args([
                "emit",
                "--session",
                "--object-path",
                path,
                "--signal",
                signal,
            ])
            .args(values)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
