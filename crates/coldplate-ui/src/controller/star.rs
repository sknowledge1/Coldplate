use std::time::Duration;

use chrono::{Days, NaiveDate};
use coldplate_ipc::ProblemKind;
use slint::{ComponentHandle, Model};

use super::Controller;
use crate::{App, AppWindow, Choice, Data, Octo, Page, Pages, Play, Updates};

const DAYS: u32 = 5;
const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
const IDLE_FOR: Duration = Duration::from_secs(30);
const DAY_FORMAT: &str = "%Y-%m-%d";

impl Controller {
    pub fn star_tick(&mut self) {
        if self.star_showing {
            if let Some(window) = self.window.upgrade() {
                window
                    .global::<App>()
                    .set_star_ask(!self.star_trouble(&window));
            }
            return;
        }
        if self.play.ui.star_asked || self.play.ui_path.is_none() {
            return;
        }
        self.count_star_day();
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
        self.star_showing = true;
        window.global::<App>().set_star_ask(true);
    }

    fn count_star_day(&mut self) {
        let today = chrono::Local::now().date_naive();
        let counted = NaiveDate::parse_from_str(&self.play.ui.star_day, DAY_FORMAT).ok();
        let new_day = counted.is_none_or(|day| day < today);
        let ahead = counted.is_some_and(|day| Some(day) > today.checked_add_days(Days::new(1)));
        if !new_day && !ahead {
            return;
        }
        if new_day {
            self.play.ui.star_days = self.play.ui.star_days.min(DAYS - 1) + 1;
        }
        self.play.ui.star_day = today.format(DAY_FORMAT).to_string();
        let _ = self.try_save_ui();
    }

    pub(super) fn star_ask_ended(&mut self) {
        self.star_showing = false;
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
        let on_page = matches!(
            window.get_page(),
            Page::Overview | Page::QuickView | Page::OtherDevice | Page::Blank
        );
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
        let busy = !self.awaiting.is_empty() || !self.pending.is_empty();
        on_page && !pages.get_editing() && !dialog && !note && !self.star_trouble(window) && !busy
    }

    fn star_trouble(&self, window: &AppWindow) -> bool {
        let app = window.global::<App>();
        let octo_trouble = self.device.is_none()
            && self.device_problem.as_ref().is_some_and(|(reason, kind)| {
                *kind != ProblemKind::Other || reason != "none is connected"
            });
        let alarm =
            self.device.is_some() && self.models.alarm_states.iter().any(|state| state == 2);
        !app.get_service_connected()
            || !app.get_problem().is_empty()
            || !window.global::<Octo>().get_changed_notice().is_empty()
            || octo_trouble
            || alarm
            || window.global::<Play>().get_maintenance()
            || app.get_safe_mode()
    }
}
