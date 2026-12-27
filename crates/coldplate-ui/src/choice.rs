use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use coldplate_engine::config::Config;
use coldplate_ipc::folders::{Folders, Machine};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::package::{self, Kind, Look, Standing, Watch};
use coldplate_ipc::taking;
use slint::ComponentHandle as _;

use crate::controller::{self, Controller};
use crate::{AppWindow, Choice};

const LOOK_AGAIN: Duration = Duration::from_secs(2);
const UNINSTALL: &str = "flatpak uninstall io.github.sknowledge1.Coldplate";
const END_SERVICE: &str = "pkill -x -u \"$USER\" coldplated";
const END_FLATPAK: &str = "flatpak kill io.github.sknowledge1.Coldplate";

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
    in_the_way: bool,
    offer: Option<Folders>,
}

type Shared = (
    slint::Weak<AppWindow>,
    Rc<RefCell<Controller>>,
    Rc<RefCell<State>>,
);

pub fn install(
    window: &AppWindow,
    controller: &Rc<RefCell<Controller>>,
    start: &taking::Start,
) -> slint::Timer {
    let missing = start.missing.clone();
    let in_the_way = start.in_the_way;
    let state = Rc::new(RefCell::new(State {
        look: Look::now(),
        watch: Watch::new(),
        stopped: false,
        folders: Folders::current().filter(|_| missing.is_none()),
        from_elsewhere: false,
        in_the_way,
        offer: Folders::current().filter(|folders| {
            missing.is_none()
                && !taking::back_file(folders).exists()
                && Config::offers_back(&folders.engine_file())
        }),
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

    if in_the_way {
        std::thread::spawn(|| {
            while crate::service_in_the_way() {
                std::thread::sleep(LOOK_AGAIN);
            }
            let _ = slint::invoke_from_event_loop(|| {
                crate::CONTROLLER.with(|slot| {
                    if let Some(controller) = slot.borrow().as_ref() {
                        move_again(controller);
                    }
                });
            });
        });
    }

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

fn move_again(controller: &Rc<RefCell<Controller>>) {
    let error = crate::start_again();
    // i18n: {0} says what went wrong
    controller.borrow_mut().problem(&trf(
        "Cannot start Coldplate again: {0}. Quit and start it yourself, so it moves its settings.",
        &[&error],
    ));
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

fn answer_back(shared: &Shared, bring: bool) -> bool {
    let offered = {
        let mut state = shared.2.borrow_mut();
        let may = state
            .look
            .as_ref()
            .is_none_or(|look| look.standing().may_take());
        if may { state.offer.take() } else { None }
    };
    let Some(folders) = offered else {
        return false;
    };
    let done = if bring {
        taking::ask_back(&folders)
    } else {
        taking::decline_back(&folders).map(|_| ())
    };
    let problem = match done {
        Err(error) => Some(trf(
            "Cannot change {0}: {1}",
            &[&taking::newer_folder(&folders).display(), &error],
        )),
        // i18n: {0} says what went wrong
        Ok(()) if bring => Some(trf(
            "Cannot start Coldplate again: {0}. Quit and start it yourself, so it brings the settings back.",
            &[&crate::start_again()],
        )),
        Ok(()) => None,
    };
    if let Some(problem) = problem {
        shared.1.borrow_mut().problem(&problem);
    }
    follow(shared);
    true
}

fn choose(shared: &Shared, pick: fn(Kind) -> Kind) {
    if use_here(shared) || answer_back(shared, pick(Kind::AppImage) == Kind::AppImage) {
        return;
    }
    let (failed, own) = {
        let mut state = shared.2.borrow_mut();
        let Some(look) = state.look.as_mut() else {
            return;
        };
        let picked = pick(look.own);
        let refusal = match coldplate_ipc::boot::run(coldplate_ipc::boot::Action::Package) {
            Ok(startup)
                if matches!(startup.as_str(), "appimage" | "flatpak")
                    && startup != picked.slug() =>
            {
                // i18n: {0} is AppImage or Flatpak
                Some(trf(
                    "Keep the {0} for now. Open Service in that copy and turn off startup before login. Then switch packages and turn it back on.",
                    &[&picked.other().name()],
                ))
            }
            Ok(_) => None,
            Err(_) => Some(tr(
                "Coldplate could not check which copy starts before login. Try choosing the package from the AppImage or restore the Flatpak’s host access.",
            )),
        };
        if let Some(reason) = refusal {
            if let Some(window) = shared.0.upgrade() {
                window.global::<Choice>().set_text(reason.into());
            }
            return;
        }
        let own = picked == look.own;
        let failed = look.choose(picked).err();
        state.watch.changed();
        (failed, own)
    };
    if let Some(error) = failed {
        let file = package::shared_file().unwrap_or_default();
        shared
            .1
            .borrow_mut()
            .problem(&trf("Cannot change {0}: {1}", &[&file.display(), &error]));
    } else if own && brings_settings() {
        move_again(&shared.1);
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
    let offered = state
        .offer
        .clone()
        .filter(|_| standing.may_take() && state.missing.is_none());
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
    if state.in_the_way {
        choice.set_asking(false);
        // i18n: the heading of a notice at the start
        choice.set_heading(tr("A Coldplate Service Is Still Running").into());
        // i18n: {0} is a folder
        let mut text = trf(
            "It uses the settings, profiles and logs where an older version kept them, so they cannot be moved to {0} yet. Coldplate asks it to stop and goes on by itself once it has stopped.",
            &[&Folders::shared_root().unwrap_or_default().display()],
        );
        text.push(' ');
        text.push_str(&if Kind::own() == Some(Kind::Flatpak) {
            // i18n: {0} is a command for a terminal
            trf(
                "If this notice stays, run this in a terminal and start Coldplate again:\n\n{0}",
                &[&END_FLATPAK],
            )
        } else if let Some(pid) = crate::service_pid() {
            // i18n: {0} and {1} are commands for a terminal
            trf(
                "If this notice stays, run this in a terminal:\n\n{0}\n\nIf it stays even then, this ends the service at once, without what it saves as it stops:\n\n{1}",
                &[&format!("kill {pid}"), &format!("kill -KILL {pid}")],
            )
        } else {
            // i18n: {0} is a command for a terminal
            trf(
                "If this notice stays, run this in a terminal:\n\n{0}",
                &[&END_SERVICE],
            )
        });
        choice.set_text(text.into());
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
    if let Some(folders) = offered {
        choice.set_asking(true);
        // i18n: the heading of a question at the start
        choice.set_heading(tr("An Older Coldplate Used These Settings").into());
        choice.set_text(
            // i18n: {0} and {1} are folders
            trf(
                "It kept only what it knew. The settings as the newer Coldplate left them are in {0}. Bring them back? The ones in use now are then kept in {1}, unchanged; what was changed since is only there.",
                &[
                    &taking::newer_folder(&folders).display(),
                    &folders.root.join("kept").display(),
                ],
            )
            .into(),
        );
        // i18n: a button: use the settings a newer version had saved
        choice.set_this_button(tr("Bring Them Back").into());
        // i18n: a button: go on with the settings as they are
        choice.set_other_button(tr("Keep the Current Ones").into());
        choice.set_logins_button("".into());
        choice.set_shown(true);
        HELD_BACK.with(|held| held.set(true));
        if !started {
            controller
                .borrow_mut()
                .set_backend(Box::new(crate::client::start(crate::deliverer())));
        }
        return;
    }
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

fn brings_settings() -> bool {
    Folders::own()
        .zip(Folders::shared())
        .is_some_and(|(own, shared)| taking::has_old(&own, &shared))
}

fn of_settings(own: Kind, asking: bool) -> Option<String> {
    let Some(shared) = Folders::shared() else {
        return (own == Kind::Flatpak).then(|| {
            // i18n: {0} is a folder
            trf(
                "This Flatpak may not reach {0}, so the two keep their settings, profiles and logs apart, and a switch carries none over.",
                &[&Folders::shared_root().unwrap_or_default().display()],
            )
        });
    };
    let folder = shared.root.display();
    let kept = shared.root.join("kept");
    let brings = brings_settings();
    let newer = Config::from_newer(&shared.engine_file()).then(|| {
        format!(
            " {}",
            coldplate_ipc::newer_settings_text(&taking::newer_folder(&shared))
        )
    });
    Some(
        match (taking::has_settings(&shared), brings, asking) {
            // i18n: {0} is a folder
            (true, false, _) => trf(
                "Both use the settings, profiles and logs in {0}, so nothing is lost either way.",
                &[&folder],
            ),
            // i18n: {0} and {2} are folders, {1} is "AppImage" or "Flatpak"
            (true, true, _) => trf(
                "Both use the settings, profiles and logs in {0}. What this {1} had before is moved to {2}, unchanged, once it is the one in use.",
                &[&folder, &own.name(), &kept.display()],
            ),
            // i18n: {0} is "AppImage" or "Flatpak", {1} and {2} are folders
            (false, true, true) => trf(
                "If you keep this {0}, its settings, profiles and logs move to {1}, and Coldplate starts again with them. Both use that folder from then on; what the other one had is kept in {2}, unchanged, once it is used.",
                &[&own.name(), &folder, &kept.display()],
            ),
            // i18n: {0} is "AppImage" or "Flatpak", {1} a folder
            (false, true, false) => trf(
                "If you switch, the settings, profiles and logs of this {0} move to {1}, and Coldplate starts again with them.",
                &[&own.name(), &folder],
            ),
            // i18n: {0} is a folder
            (false, false, _) => trf(
                "Both keep their settings, profiles and logs in {0}.",
                &[&folder],
            ),
        } + newer.as_deref().unwrap_or_default(),
    )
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
        if let Some(sentence) = of_settings(own, asking) {
            text.push_str("\n\n");
            text.push_str(&sentence);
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
        || format!("Coldplate-{}-x86_64.AppImage", env!("CARGO_PKG_VERSION")),
        |path| path.display().to_string(),
    )
}
