use std::fs;
use std::path::PathBuf;

use coldplate_ipc::folders::{Folders, Place};
use coldplate_ipc::i18n::trf;
use slint::ComponentHandle;

use super::super::{Controller, Installation};
use crate::Play;

impl Controller {
    pub fn set_installation(&mut self, installation: &Installation) {
        self.events_folder.clone_from(&installation.events);
        self.exports_folder.clone_from(&installation.exports);
        self.own_screenshots
            .clone_from(&installation.own_screenshots);
        self.login_folder.clone_from(&installation.login);
        let folder = |text: &str| Some(PathBuf::from(text)).filter(|path| path.is_absolute());
        self.config_folder = folder(&installation.config);
        self.data_folder = folder(&installation.data);
        self.screenshot_folder = Some(PathBuf::from(&self.play.ui.screenshot_folder))
            .filter(|folder| crate::screenshot::sandboxed() && folder.is_absolute())
            .or_else(|| installation.screenshots.clone());
        if let Some(window) = self.window.upgrade() {
            let play = window.global::<Play>();
            play.set_screenshot_folder_choosable(crate::screenshot::sandboxed());
            play.set_renderer(installation.renderer.as_str().into());
            play.set_config_folder(installation.config.as_str().into());
            play.set_data_folder(installation.data.as_str().into());
            play.set_kept_folder(
                self.kept_folder()
                    .map(|folder| folder.display().to_string())
                    .unwrap_or_default()
                    .into(),
            );
            let closed = Folders::shared_root().filter(|folder| {
                Folders::place() == Place::Own
                    && self.config_folder.is_some()
                    && !coldplate_ipc::sandbox::folder_open(folder)
            });
            play.set_folder_note(match closed {
                // i18n: {0} is a folder, {1} a command for a terminal
                Some(folder) => trf(
                    "This Flatpak may not reach {0}, so it keeps its own settings. To use the same settings as the AppImage, run this in a terminal and start Coldplate again: {1}",
                    &[
                        &folder.display(),
                        &coldplate_ipc::sandbox::allow_folder(&folder),
                    ],
                )
                .into(),
                None => slint::SharedString::new(),
            });
            let possible = self.login_portal.is_some()
                || self
                    .login_folder
                    .as_ref()
                    .is_some_and(|folder| fs::create_dir_all(folder).is_ok());
            play.set_autostart_possible(possible);
            play.set_autostart(self.starts_at_login(false));
            play.set_screenshot_folder(
                self.screenshot_folder
                    .as_deref()
                    .map(|folder| crate::screenshot::shown(folder).display().to_string())
                    .unwrap_or_default()
                    .into(),
            );
            window.global::<crate::App>().set_has_screenshots(
                self.screenshot_folder
                    .as_ref()
                    .is_some_and(|folder| folder.is_dir()),
            );
        }
        self.refresh_app_settings();
        self.refresh_hotkeys();
    }

    fn kept_folder(&self) -> Option<PathBuf> {
        let kept = self.data_folder.as_ref()?.join("kept");
        fs::read_dir(&kept)
            .is_ok_and(|mut sets| sets.next().is_some())
            .then_some(kept)
    }

    pub(in crate::controller) fn open_folder_of(&mut self, which: &str) {
        let folder = match which {
            "settings" => self.config_folder.clone(),
            "logs" => self.data_folder.clone(),
            "kept" => self.kept_folder(),
            "screenshots" => self.screenshot_folder.clone(),
            _ => None,
        };
        let Some(folder) = folder else {
            return;
        };
        if !self.changes_desktop {
            return;
        }
        if which == "screenshots" {
            let _ = fs::create_dir_all(&folder);
        }
        self.open_in_desktop(folder);
    }

    pub(super) fn open_in_desktop(&self, file: PathBuf) {
        if !self.changes_desktop {
            return;
        }
        std::thread::spawn(move || {
            let opened = std::process::Command::new("xdg-open")
                .arg(&file)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if !opened {
                eprintln!("cannot open {}", file.display());
            }
        });
    }
}
