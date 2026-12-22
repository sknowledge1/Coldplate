use coldplate_ipc::i18n::{tr, trf};
use slint::ComponentHandle;

use super::super::Controller;
use super::NOTICE_SCREENSHOT;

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
        let saved = self
            .screenshot_folder
            .as_deref()
            .ok_or_else(|| tr("there is no folder for screenshots"))
            .and_then(|folder| {
                crate::screenshot::save(
                    folder,
                    chrono::Local::now().naive_local(),
                    picture.width(),
                    picture.height(),
                    picture.as_bytes(),
                )
                .map_err(|error| error.to_string())
            });
        let path = match saved {
            Ok(path) => path,
            Err(reason) => {
                // i18n: {0} is what went wrong
                self.problem(&trf("Cannot save the screenshot: {0}", &[&reason]));
                return;
            }
        };
        window.global::<crate::App>().set_has_screenshots(true);
        self.show_notice(NOTICE_SCREENSHOT, &crate::screenshot::shown(&path));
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
