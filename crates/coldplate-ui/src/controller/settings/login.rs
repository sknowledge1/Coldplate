use std::fs;
use std::path::PathBuf;

use coldplate_ipc::i18n::{self, tr, tr_later, trf};
use slint::ComponentHandle;

use super::super::Controller;
use super::{APP_ID, UiSettings};
use crate::{Play, background};

pub(super) fn packaging() -> (bool, Option<String>) {
    let inside_image = match (coldplate_ipc::package::mount(), std::env::current_exe()) {
        (Some(mounted), Ok(exe)) => exe.starts_with(mounted),
        _ => false,
    };
    (
        std::env::var_os("FLATPAK_ID").is_some(),
        std::env::var("APPIMAGE").ok().filter(|_| inside_image),
    )
}

pub(in crate::controller) fn own_command() -> String {
    match packaging() {
        (true, _) => format!("flatpak run {APP_ID}"),
        (false, Some(image)) => format!("\"{image}\""),
        _ => std::env::current_exe().map_or_else(
            |_| "coldplate".to_string(),
            |path| format!("\"{}\"", path.display()),
        ),
    }
}

pub fn login_folder() -> Option<PathBuf> {
    Some(super::super::host_folder("XDG_CONFIG_HOME", ".config")?.join("autostart"))
}

pub fn login_choices() -> (bool, bool, u32) {
    let ui: UiSettings = super::super::config_folder()
        .and_then(|folder| fs::read_to_string(folder.join("ui.json")).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    (
        ui.login_service,
        ui.login_window,
        ui.start_delay.min(MOST_START_DELAY),
    )
}

fn autostart_file(folder: &std::path::Path) -> PathBuf {
    folder.join(format!("{APP_ID}.Service.desktop"))
}

fn worded_line(key: &str, text: &'static str) -> String {
    let mut lines = format!("{key}={text}\n");
    for language in i18n::languages() {
        let Some(catalogue) = i18n::catalogue(language.code) else {
            continue;
        };
        let said = catalogue.get(text);
        if said != text {
            let said = said.replace('\\', "\\\\").replace('\n', "\\n");
            lines.push_str(&format!("{key}[{}]={said}\n", language.code));
        }
    }
    lines
}

pub(in crate::controller) const MOST_START_DELAY: u32 = 300;

fn own_program() -> Vec<String> {
    match packaging() {
        (true, _) => ["flatpak", "run", APP_ID].map(String::from).to_vec(),
        (false, Some(image)) => vec![image],
        _ => vec![std::env::current_exe().map_or_else(
            |_| "coldplate".to_string(),
            |path| path.display().to_string(),
        )],
    }
}

fn service_program() -> Vec<String> {
    match packaging() {
        (true, _) => ["flatpak", "run", "--command=coldplated", APP_ID, "run"]
            .map(String::from)
            .to_vec(),
        _ => {
            let mut words = own_program();
            words.push("--service".into());
            words
        }
    }
}

fn plain_word(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-=:+,@".contains(c))
}

fn exec_word(word: &str) -> String {
    if plain_word(word) {
        return word.to_string();
    }
    let mut quoted = String::from("\"");
    for c in word.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

fn shell_word(word: &str) -> String {
    if plain_word(word) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn exec_line(program: &[String], delay: u32) -> String {
    if delay == 0 {
        return program
            .iter()
            .map(|word| exec_word(word))
            .collect::<Vec<_>>()
            .join(" ");
    }
    let script = format!(
        "sleep {delay}; exec {}",
        program
            .iter()
            .map(|word| shell_word(word))
            .collect::<Vec<_>>()
            .join(" ")
    );
    format!("sh -c {}", exec_word(&script))
}

fn autostart_entry() -> String {
    let command = exec_line(&service_program(), 0);
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         {name}\
         {comment}\
         Exec={command}\n\
         Icon={APP_ID}\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n",
        name = worded_line("Name", tr_later("Coldplate service")),
        comment = worded_line(
            "Comment",
            tr_later("Feeds software sensors, writes the data logs and runs the automation"),
        ),
    )
}

fn app_autostart_file(folder: &std::path::Path) -> PathBuf {
    folder.join(format!("{APP_ID}.desktop"))
}

pub(super) fn app_autostart_entry(delay: u32) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Coldplate\n\
         {comment}\
         Exec={command}\n\
         Icon={APP_ID}\n\
         X-GNOME-Autostart-enabled=true\n",
        comment = worded_line(
            "Comment",
            tr_later("Fan and pump control for water-cooled computers"),
        ),
        command = exec_line(&own_program(), delay),
    )
}

pub fn own_login_files() -> Vec<PathBuf> {
    let (Some(folder), (_, Some(image))) = (login_folder(), packaging()) else {
        return Vec::new();
    };
    let written = [image.clone(), exec_word(&image)];
    [app_autostart_file(&folder), autostart_file(&folder)]
        .into_iter()
        .filter(|file| {
            fs::read_to_string(file).is_ok_and(|entry| {
                entry
                    .lines()
                    .filter_map(|line| line.strip_prefix("Exec="))
                    .any(|line| written.iter().any(|word| line.contains(word.as_str())))
            })
        })
        .collect()
}

pub(super) fn set_login_file(file: &std::path::Path, entry: Option<String>) -> std::io::Result<()> {
    match entry {
        Some(entry) => {
            if let Some(folder) = file.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(file, entry)
        }
        None => match fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
}

impl Controller {
    pub fn set_login_portal(&mut self, ask: Box<dyn Fn(bool)>) {
        self.login_portal = Some(ask);
    }

    pub(super) fn login_file(&self, window: bool) -> Option<PathBuf> {
        let folder = self.login_folder.as_ref()?;
        Some(if window {
            app_autostart_file(folder)
        } else {
            autostart_file(folder)
        })
    }

    pub(super) fn starts_at_login(&self, window: bool) -> bool {
        match (&self.login_portal, window) {
            (Some(_), false) => self.play.ui.login_service,
            (Some(_), true) => self.play.ui.login_window,
            (None, _) => self.login_file(window).is_some_and(|file| file.exists()),
        }
    }

    pub fn follow_login(&mut self) {
        let own = if self.login_portal.is_some() {
            "portal"
        } else {
            "files"
        };
        let by = std::mem::replace(&mut self.play.ui.login_by, own.to_string());
        let before = (self.play.ui.login_service, self.play.ui.login_window);
        let moved = !by.is_empty() && by != own;
        if let Some(ask) = &self.login_portal {
            if moved {
                ask(before.0 || before.1);
            }
        } else if self.login_folder.is_some() {
            let delay = self.play.ui.start_delay;
            let entries = [
                (false, (moved && before.0).then(autostart_entry)),
                (
                    true,
                    (moved && before.1).then(|| app_autostart_entry(delay)),
                ),
            ];
            for (window, entry) in entries {
                if let (Some(file), Some(entry)) = (self.login_file(window), entry)
                    && let Err(error) = set_login_file(&file, Some(entry))
                {
                    self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
                }
            }
            self.play.ui.login_service = self.starts_at_login(false);
            self.play.ui.login_window = self.starts_at_login(true);
        }
        let ui = &self.play.ui;
        if by != own || before != (ui.login_service, ui.login_window) {
            self.save_ui();
        }
        if let Some(window) = self.window.upgrade() {
            window
                .global::<Play>()
                .set_autostart(self.starts_at_login(false));
        }
        self.refresh_app_settings();
    }

    pub(super) fn choose_login(&mut self, window: bool, enabled: bool) {
        let ui = &mut self.play.ui;
        let before = ui.login_service || ui.login_window;
        if window {
            ui.login_window = enabled;
        } else {
            ui.login_service = enabled;
        }
        let after = ui.login_service || ui.login_window;
        self.save_ui();
        if before != after
            && let Some(ask) = &self.login_portal
        {
            ask(after);
        }
    }

    pub fn login_answered(&mut self, asked: bool, answer: &background::Answer) {
        let wanted = self.play.ui.login_service || self.play.ui.login_window;
        if !asked || !wanted {
            return;
        }
        let note = match answer {
            background::Answer::Set(true) => return,
            background::Answer::Set(false) | background::Answer::Refused => {
                tr("The desktop did not let Coldplate start when you log in.")
            }
            // i18n: {0} is what went wrong
            background::Answer::Failed(error) => trf(
                "Cannot ask the desktop to start Coldplate when you log in: {0}",
                &[error],
            ),
        };
        self.play.ui.login_service = false;
        self.play.ui.login_window = false;
        self.save_ui();
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_autostart(false);
        }
        self.refresh_app_settings();
        self.problem(&note);
    }

    pub(in crate::controller) fn set_autostart(&mut self, enabled: bool) {
        if self.login_portal.is_some() {
            self.choose_login(false, enabled);
            if let Some(window) = self.window.upgrade() {
                window.global::<Play>().set_autostart(enabled);
            }
            return;
        }
        let Some(file) = self.login_file(false) else {
            return;
        };
        if let Err(error) = set_login_file(&file, enabled.then(autostart_entry)) {
            // i18n: {0} is a file, {1} what the system said went wrong
            self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
        }
        self.play.ui.login_service = file.exists();
        self.save_ui();
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_autostart(file.exists());
        }
    }

    pub(super) fn rewrite_login_files(&mut self) {
        let delay = self.play.ui.start_delay;
        if let Some(file) = self.login_file(true).filter(|file| file.exists())
            && let Err(error) = set_login_file(&file, Some(app_autostart_entry(delay)))
        {
            self.problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
        }
    }
}

impl Controller {
    pub(in crate::controller) fn boot(&mut self, change: Option<(bool, bool)>) {
        use coldplate_ipc::boot::{Action, Error, run};
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<crate::App>();
        let play = window.global::<Play>();
        if app.get_separate_octo()
            || play.get_boot_busy()
            || (matches!(change, Some((true, _))) && self.starts_at_login(false))
        {
            return;
        }
        if app.get_demo() {
            play.set_boot_state(
                if matches!(change, Some((true, _))) {
                    "on"
                } else {
                    "off"
                }
                .into(),
            );
            if change.is_some() {
                play.set_boot_note(
                    tr("Demo only. Startup settings on this computer have not changed.").into(),
                );
            }
            return;
        }
        play.set_boot_busy(true);
        let weak = window.as_weak();
        std::thread::spawn(move || {
            let changed = change.map(|(enable, keep_linger)| {
                run(if enable {
                    Action::Enable
                } else {
                    Action::Disable { keep_linger }
                })
            });
            let status = run(Action::Check);
            let _ = weak.upgrade_in_event_loop(move |window| {
                let play = window.global::<Play>();
                let state = status.as_deref().unwrap_or_default();
                let note = match (&status, &changed) {
                    (Ok(_), Some(Err(Error::Folder))) if state == "off" =>
                        tr("Coldplate could not start before login from this folder. Check that the program can run here and that systemd-analyze is installed. Login start is still off."),
                    (Ok(_), Some(Err(Error::NotAllowed))) if state == "off" && !play.get_autostart() && matches!(change, Some((true, _))) =>
                        tr("The password prompt was closed, or the password was refused. Nothing was changed. Login start is still off."),
                    (Ok(_), Some(Err(Error::NotAllowed))) if state == "on" && matches!(change, Some((false, _))) =>
                        tr("The password prompt was closed, or the password was refused. Nothing was changed."),
                    (Err(Error::Failed(error)), _) | (_, Some(Err(Error::Failed(error)))) if !error.is_empty() => {
                        // i18n: {0} is the reason given by the system
                        trf("Could not verify startup settings. Check the user guide. {0}", &[error])
                    }
                    (Err(_), _) | (_, Some(Err(_))) => tr("Could not finish startup setup. Check the user guide under Before login."),
                    (_, Some(Ok(_))) if change.is_some_and(|(enable, _)| state == if enable { "on" } else { "off" }) =>
                        tr("Restart the computer to apply the change. The running service is unaffected."),
                    (_, Some(Ok(_))) => tr("Could not verify the change. Check startup settings before restarting."),
                    (_, None) => String::new(),
                };
                play.set_boot_state(state.into());
                play.set_boot_note(note.into());
                play.set_boot_busy(false);
            });
        });
    }
}
