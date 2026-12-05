use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use coldplate_ipc::folders::{Folders, Machine};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::package::{self, Kind, Look, Standing, Watch};
use slint::ComponentHandle as _;

use crate::controller::{self, Controller};
use crate::{AppWindow, Choice};

const LOOK_AGAIN: Duration = Duration::from_secs(2);
const UNINSTALL: &str = "flatpak uninstall io.github.sknowledge1.Coldplate";

thread_local! {
    static HELD_BACK: Cell<bool> = const { Cell::new(false) };
}

pub fn held_back() -> bool {
    HELD_BACK.with(Cell::get)
}

struct State {
    look: Option<Look>,
    watch: Watch,
    stopped: bool,
    folders: Option<Folders>,
    from_elsewhere: bool,
    missing: Option<PathBuf>,
}

type Shared = (
    slint::Weak<AppWindow>,
    Rc<RefCell<Controller>>,
    Rc<RefCell<State>>,
);

pub fn install(
    window: &AppWindow,
    controller: &Rc<RefCell<Controller>>,
    missing: Option<PathBuf>,
) -> slint::Timer {
    let state = Rc::new(RefCell::new(State {
        look: Look::now(),
        watch: Watch::new(),
        stopped: false,
        folders: Folders::current().filter(|_| missing.is_none()),
        from_elsewhere: false,
        missing,
    }));
    let shared: Shared = (window.as_weak(), Rc::clone(controller), state);
    follow(&shared);

    let choice = window.global::<Choice>();
    choice.on_use_this({
        let shared = shared.clone();
        move || choose(&shared, |own| own)
    });
    choice.on_use_other({
        let shared = shared.clone();
        move || choose(&shared, Kind::other)
    });
    choice.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    choice.on_remove_logins({
        let shared = shared.clone();
        move || {
            for file in controller::own_login_files() {
                if let Err(error) = std::fs::remove_file(&file) {
                    shared
                        .1
                        .borrow_mut()
                        .problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
                }
            }
            follow(&shared);
        }
    });

    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, LOOK_AGAIN, move || {
        let changed = {
            let mut state = shared.2.borrow_mut();
            let changed = state.watch.changed();
            if changed {
                state.look = Look::read();
            }
            changed || state.from_elsewhere
        };
        if changed {
            follow(&shared);
        }
    });
    timer
}

fn use_here(shared: &Shared) -> bool {
    let folders = {
        let state = shared.2.borrow();
        if !state.from_elsewhere {
            return false;
        }
        state.folders.clone()
    };
    if let Some(folders) = folders
        && let Err(error) = folders.mark_machine()
    {
        shared.1.borrow_mut().problem(&trf(
            "Cannot change {0}: {1}",
            &[&folders.machine_file().display(), &error],
        ));
    }
    follow(shared);
    true
}

fn choose(shared: &Shared, pick: fn(Kind) -> Kind) {
    if use_here(shared) {
        return;
    }
    let failed = {
        let mut state = shared.2.borrow_mut();
        let Some(look) = state.look.as_mut() else {
            return;
        };
        let failed = look.choose(pick(look.own)).err();
        state.watch.changed();
        failed
    };
    if let Some(error) = failed {
        let file = package::shared_file().unwrap_or_default();
        shared
            .1
            .borrow_mut()
            .problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
    }
    follow(shared);
}

fn follow(shared: &Shared) {
    let Some(window) = shared.0.upgrade() else {
        return;
    };
    let controller = &shared.1;
    let mut state = shared.2.borrow_mut();
    let standing = state.look.as_ref().map_or(Standing::Alone, Look::standing);
    let choice = window.global::<Choice>();
    let started = controller.borrow().has_backend();
    if let Some(folder) = &state.missing {
        choice.set_asking(false);
        let note = Folders::own()
            .map(|own| coldplate_ipc::folders::Note::file(&own))
            .unwrap_or_default();
        if coldplate_ipc::sandbox::folder_open(folder) {
            // i18n: the heading of a notice at the start
            choice.set_heading(tr("The Settings Folder Is Missing").into());
            choice.set_text(
                // i18n: {0} is the missing folder, {1} a file
                trf(
                    "Coldplate keeps its settings, profiles and logs in {0}, and that folder is not there. Nothing is changed and the device is left alone. Bring the folder back and start Coldplate again. To start without settings instead, delete {1} first.",
                    &[&folder.display(), &note.display()],
                )
                .into(),
            );
        } else {
            // i18n: the heading of a notice at the start
            choice.set_heading(tr("This Flatpak May Not Reach the Settings Folder").into());
            choice.set_text(
                // i18n: {0} is a folder, {1} a command for a terminal, {2} a file
                trf(
                    "Coldplate keeps its settings, profiles and logs in {0}, and this Flatpak is no longer allowed to reach that folder. Nothing is changed and the device is left alone. To allow it, run this in a terminal and start Coldplate again:\n\n{1}\n\nTo start without settings instead, delete {2} first.",
                    &[
                        &folder.display(),
                        &coldplate_ipc::sandbox::allow_folder(folder),
                        &note.display(),
                    ],
                )
                .into(),
            );
        }
        choice.set_this_button("".into());
        choice.set_quit_button(tr("Quit Coldplate").into());
        choice.set_logins_button("".into());
        choice.set_shown(true);
        HELD_BACK.with(|held| held.set(true));
        return;
    }
    let elsewhere = state
        .folders
        .as_ref()
        .filter(|folders| folders.machine() == Machine::Other);
    if let Some(folders) = elsewhere {
        choice.set_asking(false);
        // i18n: the heading of a question at the start
        choice.set_heading(tr("These Settings Come from Another Computer").into());
        choice.set_text(
            // i18n: {0} is a folder
            trf(
                "The settings in {0} were last used on another computer. Coldplate leaves the device alone until you decide. Use them here if they were made for the devices of this computer. Otherwise quit and move the folder away; Coldplate then starts without settings.",
                &[&folders.settings.display()],
            )
            .into(),
        );
        // i18n: a button: use on this computer the settings last used on another one
        choice.set_this_button(tr("Use Them Here").into());
        choice.set_quit_button(tr("Quit Coldplate").into());
        choice.set_logins_button("".into());
        choice.set_shown(true);
        HELD_BACK.with(|held| held.set(true));
        state.from_elsewhere = true;
        return;
    }
    state.from_elsewhere = false;
    match (standing, state.look.as_ref()) {
        (Standing::Undecided | Standing::NotChosen, Some(look)) => {
            let asking = standing == Standing::Undecided;
            let texts = Texts::of(look, asking);
            choice.set_asking(asking);
            choice.set_heading(texts.heading.into());
            choice.set_text(texts.text.into());
            choice.set_this_button(texts.this_button.into());
            choice.set_other_button(texts.other_button.into());
            choice.set_quit_button(tr("Quit Coldplate").into());
            choice.set_logins_button(texts.logins_button.into());
            choice.set_shown(true);
            HELD_BACK.with(|held| held.set(!asking || !started));
            if !asking && started && !state.stopped {
                state.stopped = true;
                controller.borrow_mut().stop_service();
            }
        }
        _ => {
            choice.set_shown(false);
            HELD_BACK.with(|held| held.set(false));
            if !started {
                controller
                    .borrow_mut()
                    .set_backend(Box::new(crate::client::start(crate::deliverer())));
            } else if std::mem::take(&mut state.stopped) {
                controller.borrow_mut().start_service(false);
            }
        }
    }
}

struct Texts {
    heading: String,
    text: String,
    this_button: String,
    other_button: String,
    logins_button: String,
}

impl Texts {
    fn of(look: &Look, asking: bool) -> Self {
        let own = look.own;
        let other = own.other();
        let mut text = if asking {
            match own {
                Kind::AppImage => {
                    tr("This is the AppImage, and the Flatpak of Coldplate is installed too.")
                }
                Kind::Flatpak => tr(
                    "This is the Flatpak, and the AppImage of Coldplate ran on this computer too.",
                ),
            }
        } else {
            // i18n: {0} is this kind of installation, {1} the other one: "AppImage" or "Flatpak"
            trf(
                "This {0} does not start its service or touch the device while the {1} is chosen, so the two never control it at the same time. Use Coldplate from the {1}, or switch to this {0}: the service of the {1} then stops and this one takes over.",
                &[&own.name(), &other.name()],
            )
        };
        if own == Kind::Flatpak {
            let record = look.other_record().cloned().unwrap_or_default();
            text.push(' ');
            // i18n: {0} is a date and time, {1} the file of the AppImage
            text.push_str(&trf(
                "The Flatpak cannot look outside its sandbox, so it knows of the AppImage only from its last run, on {0} from {1}.",
                &[&controller::time_text(record.seen), &shown_path(record.path)],
            ));
        }
        if asking {
            text.push(' ');
            text.push_str(&tr(
                "Only one of them may run the service and control the device. Choose the one to keep using; the other then starts no service until it is chosen instead.",
            ));
        }
        text.push_str("\n\n");
        text.push_str(&match (asking, own) {
            (true, Kind::AppImage) => trf("To remove the Flatpak: {0}", &[&UNINSTALL]),
            (true, Kind::Flatpak) => {
                let path = look.other_record().and_then(|record| record.path.clone());
                // i18n: {0} is the file of the AppImage
                trf("To remove the AppImage, delete {0}.", &[&shown_path(path)])
            }
            (false, Kind::AppImage) => {
                let path = std::env::var_os("APPIMAGE").map(PathBuf::from);
                // i18n: {0} is the file of this AppImage
                trf("To remove this AppImage, delete {0}.", &[&shown_path(path)])
            }
            (false, Kind::Flatpak) => trf("To remove this Flatpak: {0}", &[&UNINSTALL]),
        });
        let logins = !asking && own == Kind::AppImage && !controller::own_login_files().is_empty();
        Self {
            heading: if asking {
                tr("Coldplate Is Installed Twice")
            } else {
                // i18n: {0} is "AppImage" or "Flatpak"
                trf("Coldplate Is Set to Use the {0}", &[&other.name()])
            },
            text,
            this_button: if asking {
                // i18n: a button; {0} is "AppImage" or "Flatpak"
                trf("Keep This {0}", &[&own.name()])
            } else {
                // i18n: a button; {0} is "AppImage" or "Flatpak"
                trf("Use This {0} Instead", &[&own.name()])
            },
            // i18n: a button; {0} is "AppImage" or "Flatpak"
            other_button: trf("Keep the {0}", &[&other.name()]),
            logins_button: if logins {
                // i18n: a button: remove this AppImage's entries in the desktop's autostart folder
                tr("Do Not Start This AppImage at Login")
            } else {
                String::new()
            },
        }
    }
}

fn shown_path(path: Option<PathBuf>) -> String {
    path.map_or_else(
        || "Coldplate-x86_64.AppImage".to_string(),
        |path| path.display().to_string(),
    )
}
