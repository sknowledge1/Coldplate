use std::fs;
use std::io;
use std::path::PathBuf;

use coldplate_ipc::i18n::tr;

pub use coldplate_ipc::Finish;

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

fn svg(finish: Finish) -> &'static str {
    match finish {
        Finish::Copper => include_str!(art!(
            "copper",
            "scalable/apps/io.github.sknowledge1.Coldplate.svg"
        )),
        Finish::Black => include_str!(art!(
            "black",
            "scalable/apps/io.github.sknowledge1.Coldplate.svg"
        )),
        Finish::White => include_str!(art!(
            "white",
            "scalable/apps/io.github.sknowledge1.Coldplate.svg"
        )),
    }
}

pub fn pixels(finish: Finish) -> Option<(u32, u32, Vec<u8>)> {
    coldplate_engine::icons::pixels(finish)
}

fn own_icon_file() -> Option<PathBuf> {
    Some(
        crate::controller::host_folder("XDG_DATA_HOME", ".local/share")?
            .join("icons/hicolor/scalable/apps")
            .join(format!("{}.svg", crate::APP_ID)),
    )
}

pub fn desktop_finish() -> Finish {
    let written = own_icon_file().and_then(|file| fs::read_to_string(file).ok());
    Finish::ALL
        .into_iter()
        .find(|finish| written.as_deref() == Some(svg(*finish)))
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
    fs::write(&file, svg(finish))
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
