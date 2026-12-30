use coldplate_ipc::AskedPage;
use coldplate_ipc::i18n::{tr, trf};
use slint::{ComponentHandle, Model};

use super::super::Controller;
use super::UiSettings;
use crate::{Pages, collector, icon};

pub(super) fn tray_note() -> String {
    let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|part| part.eq_ignore_ascii_case("gnome"))
    });
    if gnome {
        tr(
            "GNOME shows no tray icons. Coldplate keeps running when you close the window. Stop it on the \
             Service page. For a tray icon, install the extension \"AppIndicator and KStatusNotifierItem \
             Support\", then log in again.",
        )
    } else {
        tr(
            "This desktop shows no tray icons. Coldplate keeps running when you close the window. Stop it on \
             the Service page.",
        )
    }
}

fn system_and_desktop() -> String {
    let release = ["/run/host/os-release", "/etc/os-release"]
        .iter()
        .find_map(|file| std::fs::read_to_string(file).ok())
        .unwrap_or_default();
    let system = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map_or("Linux", |name| name.trim_matches('"'));
    let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let mut text = system.to_owned();
    if let Some(desktop) = set("XDG_CURRENT_DESKTOP") {
        text.push_str(&format!(" with {desktop}"));
    }
    if let Some(session) = set("XDG_SESSION_TYPE") {
        text.push_str(&format!(" on {session}"));
    }
    text
}

fn bug_form(version: &str, desktop: &str) -> String {
    let escaped = |text: &str| -> String {
        text.bytes()
            .map(|byte| match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(byte).to_string()
                }
                _ => format!("%{byte:02X}"),
            })
            .collect()
    };
    format!(
        "{}/issues/new?template=bug.yml&version={}&desktop={}",
        env!("CARGO_PKG_REPOSITORY"),
        escaped(version),
        escaped(desktop)
    )
}

pub struct DesktopPage {
    name: String,
    known: bool,
}

impl DesktopPage {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            known: false,
        }
    }

    fn follow(&mut self, chosen: String) -> bool {
        self.known |= chosen == self.name;
        if self.known && !chosen.is_empty() {
            self.name = chosen;
        }
        self.known
    }
}

impl Controller {
    pub(in crate::controller) fn show_page_asked(&mut self, page: &str, desktop: bool) {
        let position = match AskedPage::of(page, &self.page_names()) {
            AskedPage::Missing => {
                self.page_gone(page);
                return;
            }
            AskedPage::At(position) if !desktop => position,
            AskedPage::Close if !desktop => return,
            asked => {
                if let Some(put) = &self.desktop {
                    put((asked != AskedPage::Close).then(|| page.to_string()));
                }
                return;
            }
        };
        if let Some(window) = self.window.upgrade() {
            window.set_page(crate::Page::Overview);
        }
        self.show_page(position as i32);
    }

    fn page_gone(&mut self, page: &str) {
        self.problem(&trf(
            // i18n: an action or the desktop should show an overview page that was deleted or renamed; {0} is its name
            "The overview page “{0}” is no longer there.",
            &[&page],
        ));
    }

    pub fn desktop_page_at_start(&mut self) -> Option<String> {
        let page = self.desktop_page()?;
        if self.page_on_desktop().is_none() {
            self.page_gone(&page);
            return None;
        }
        Some(page)
    }

    pub fn set_changes_desktop(&mut self) {
        self.changes_desktop = true;
        if std::env::var_os("FLATPAK_ID").is_none() && icon::desktop_finish() != self.play.ui.icon {
            let _ = icon::set_desktop_finish(self.play.ui.icon);
        }
    }

    pub fn set_desktop(&mut self, put: Box<dyn Fn(Option<String>)>) {
        self.desktop = Some(put);
    }

    pub fn desktop_page(&self) -> Option<String> {
        Some(self.play.ui.desktop_page.clone()).filter(|page| !page.is_empty())
    }

    pub fn set_desktop_page(&mut self, page: Option<&str>) {
        let page = page.unwrap_or_default();
        if self.play.ui.desktop_page != page {
            self.play.ui.desktop_page = page.to_string();
            self.save_ui();
        }
        self.refresh_desktop_mark();
    }

    pub(in crate::controller) fn refresh_desktop_mark(&mut self) {
        let index = self
            .desktop_page()
            .and_then(|page| self.page_names().iter().position(|name| *name == page))
            .map_or(-1, |index| index as i32);
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_desktop_page(index);
        }
    }

    pub(in crate::controller) fn page_on_desktop(&self) -> Option<usize> {
        let page = self.desktop_page()?;
        self.page_names().iter().position(|name| *name == page)
    }

    pub fn follow_desktop_choice(&mut self, shown: &mut DesktopPage) {
        let Some(chosen) = self
            .play
            .ui_path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<UiSettings>(&text).ok())
            .map(|ui| ui.desktop_page)
        else {
            return;
        };
        if !shown.follow(chosen) {
            return;
        }
        let place = self
            .page_names()
            .iter()
            .position(|name| *name == shown.name);
        if let Some(index) = place
            && index != self.current_page()
        {
            self.show_page(index as i32);
        }
    }

    pub(in crate::controller) fn follow_desktop_page(
        &mut self,
        was: Option<usize>,
        now: impl FnOnce(usize) -> Option<usize>,
    ) {
        let Some(was) = was else {
            return;
        };
        match now(was).and_then(|index| self.page_names().into_iter().nth(index)) {
            Some(page) => self.set_desktop_page(Some(&page)),
            None => {
                if let Some(put) = &self.desktop {
                    put(None);
                }
            }
        }
    }

    pub fn tray_arrived(&mut self, shown: bool) {
        self.tray_missing = !shown;
        self.refresh_app_settings();
        let note = if shown || self.play.ui.tray_note_seen {
            String::new()
        } else {
            tray_note()
        };
        if let Some(window) = self.window.upgrade()
            && !window.get_desktop_mode()
        {
            window.global::<crate::App>().set_tray_note(note.into());
        }
    }

    pub(in crate::controller) fn tray_note_dismissed(&mut self) {
        self.play.ui.tray_note_seen = true;
        self.save_ui();
        if let Some(window) = self.window.upgrade() {
            window.global::<crate::App>().set_tray_note("".into());
        }
    }

    pub(in crate::controller) fn ask_for_page(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        let wanted = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)
            .and_then(|device| {
                let page = device.pages.row_data(app.get_other_missing() as usize)?;
                Some(collector::Wanted {
                    request: page.request.into(),
                    shown: format!("{}, {}", device.name, page.name),
                })
            });
        collector::ask(&window, wanted);
    }

    pub(in crate::controller) fn create_report(&mut self) {
        if let Some(window) = self.window.upgrade() {
            collector::ask(&window, None);
        }
    }

    pub(in crate::controller) fn open_project_page(&mut self) {
        self.star_ask_ended();
        self.open_page(env!("CARGO_PKG_REPOSITORY").to_owned());
    }

    pub(in crate::controller) fn report_bug(&mut self) {
        let package =
            coldplate_ipc::package::Kind::own().map_or("other package", |kind| kind.name());
        let version = format!("Coldplate {}, {package}", env!("CARGO_PKG_VERSION"));
        self.open_page(bug_form(&version, &system_and_desktop()));
    }

    pub(in crate::controller) fn open_page(&mut self, page: String) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        window.global::<crate::App>().set_unopened_page("".into());
        let weak = window.as_weak();
        crate::update::open_or(&page.clone(), move || {
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.global::<crate::App>().set_unopened_page(page.into());
                window.set_page(crate::Page::Help);
            });
        });
    }
}
