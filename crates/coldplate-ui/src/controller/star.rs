use std::time::Duration;

use coldplate_ipc::ProblemKind;
use slint::{ComponentHandle, Model};

use super::Controller;
use crate::{App, AppWindow, Choice, Data, Octo, Page, Pages, Play, Updates};

const DAYS: u32 = 5;
const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
const IDLE_FOR: Duration = Duration::from_secs(30);

impl Controller {
    pub fn star_tick(&mut self) {
        if self.play.ui.star_asked || self.play.ui_path.is_none() {
            return;
        }
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        if today != self.play.ui.star_day {
            self.play.ui.star_day = today;
            self.play.ui.star_days = (self.play.ui.star_days + 1).min(DAYS);
            self.save_ui();
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if self.play.ui.star_days < DAYS
            || self.opened_at.elapsed() < OPEN_FOR
            || !crate::shortcuts::idle_for().is_some_and(|idle| idle >= IDLE_FOR)
            || !self.star_calm(&window)
        {
            return;
        }
        self.merge_star();
        if self.play.ui.star_asked {
            return;
        }
        self.play.ui.star_asked = true;
        if self.try_save_ui().is_err() {
            self.play.ui.star_asked = false;
            return;
        }
        window.global::<App>().set_star_ask(true);
    }

    pub(super) fn star_ask_ended(&mut self) {
        if !self.play.ui.star_asked {
            self.play.ui.star_asked = true;
            self.save_ui();
        }
        if let Some(window) = self.window.upgrade() {
            window.global::<App>().set_star_ask(false);
        }
    }

    fn star_calm(&self, window: &AppWindow) -> bool {
        let app = window.global::<App>();
        let octo = window.global::<Octo>();
        let pages = window.global::<Pages>();
        let play = window.global::<Play>();
        let updates = window.global::<Updates>();
        let on_page = matches!(window.get_page(), Page::Overview | Page::QuickView);
        let dialog = window.global::<Choice>().get_shown()
            || updates.get_asking()
            || octo.get_import_asking()
            || octo.get_picking_override()
            || !octo.get_alarm_question().is_empty()
            || !window.global::<Data>().get_question().is_empty();
        let note = !app.get_notice().is_empty()
            || !pages.get_notice().is_empty()
            || !play.get_notice().is_empty()
            || !updates.get_toast().is_empty()
            || !app.get_tray_note().is_empty();
        let octo_trouble = self.device.is_none()
            && self.device_problem.as_ref().is_some_and(|(reason, kind)| {
                *kind != ProblemKind::Other || super::access_denied(reason)
            });
        let alarm =
            self.device.is_some() && self.models.alarm_states.iter().any(|state| state == 2);
        let trouble = !app.get_service_connected()
            || !app.get_problem().is_empty()
            || !octo.get_changed_notice().is_empty()
            || octo_trouble
            || self.seen.iter().any(|seen| seen.unreachable)
            || alarm
            || play.get_maintenance()
            || app.get_safe_mode();
        let busy = !self.awaiting.is_empty() || !self.pending.is_empty();
        on_page && !pages.get_editing() && !dialog && !note && !trouble && !busy
    }
}
