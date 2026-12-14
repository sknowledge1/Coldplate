use coldplate_ipc::i18n::{tr, trf};
use slint::ComponentHandle;

use super::super::Controller;
use super::NOTICE_SCREENSHOT;
use crate::Play;

impl Controller {
    pub(in crate::controller) fn take_screenshot(&mut self) {
        self.hide_pairing();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let taken = window.window().take_snapshot();
        let picture = match taken {
            Ok(picture) => picture,
            Err(error) => {
                // i18n: {0} is what went wrong
                self.problem(&trf("Cannot take a screenshot: {0}", &[&error]));
                return;
            }
        };
        let when = chrono::Local::now().naive_local();
        let folders = [self.screenshot_folder.clone(), self.own_screenshots.clone()];
        let mut failed = None;
        let mut saved = None;
        for folder in folders.into_iter().flatten() {
            match crate::screenshot::save(
                &folder,
                when,
                picture.width(),
                picture.height(),
                picture.as_bytes(),
            ) {
                Ok(path) => {
                    self.screenshot_folder = Some(folder);
                    saved = Some(path);
                    break;
                }
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        let Some(path) = saved else {
            let reason = failed.map_or_else(
                || tr("there is no folder for screenshots"),
                |error| error.to_string(),
            );
            // i18n: {0} is what went wrong
            self.problem(&trf("Cannot save the screenshot: {0}", &[&reason]));
            return;
        };
        let app = window.global::<crate::App>();
        app.set_has_screenshots(true);
        window.global::<Play>().set_screenshot_folder(
            path.parent()
                .map(|folder| crate::screenshot::shown(folder).display().to_string())
                .unwrap_or_default()
                .into(),
        );
        self.show_notice(NOTICE_SCREENSHOT, &crate::screenshot::shown(&path));
    }

    pub fn set_screenshot_folder(&mut self, folder: &std::path::Path) {
        self.play.ui.screenshot_folder = folder.to_string_lossy().into_owned();
        self.save_ui();
        self.screenshot_folder = Some(folder.to_path_buf());
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_screenshot_folder(
                crate::screenshot::shown(folder)
                    .display()
                    .to_string()
                    .into(),
            );
            window
                .global::<crate::App>()
                .set_has_screenshots(folder.is_dir());
        }
    }

    pub(in crate::controller) fn show_notice(&mut self, kind: i32, path: &std::path::Path) {
        self.show_notice_text(kind, &path.display().to_string());
    }

    pub(in crate::controller) fn show_notice_text(&mut self, kind: i32, text: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        app.set_notice_kind(kind);
        app.set_notice(text.into());
        let weak = window.as_weak();
        self.notice_timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_secs(2),
            move || {
                if let Some(window) = weak.upgrade() {
                    window.global::<crate::App>().set_notice("".into());
                }
            },
        );
    }
}
